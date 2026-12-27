//! Pure-Rust, header-only `.uasset` / `.umap` static package analyzer (zero Unreal Editor boot).
//!
//! Reads only the bounded prefix (`uasset_max_header_read_bytes`, default 512 KiB) via
//! `ReadOnlyFs::read_prefix` so multi-gigabyte texture/mesh bulk data is never loaded into RAM.
//!
//! Parses `FPackageFileSummary` (UE4 & UE5), `NameMap`, and `ImportMap` with strictly
//! bounds-checked arithmetic, a bounded Kani harness and property tests
//! to detect:
//! - Corrupt or truncated `.uasset` / `.umap` package headers
//! - Imports with an `ObjectRedirector` class
//! - Editor-like import names for optional review (not runtime dependencies)
//! - Excessive hard package imports (CDO / Blueprint resident-memory bloat)
//! - Circular hard-reference cycles across workspace `.uasset` / `.umap` packages (Tarjan SCC)

use std::collections::{BTreeSet, HashMap};

use binrw::{io::Cursor, BinRead, Endian};
use camino::Utf8Path;
use lintpile_core::{
    Confidence, Diagnostic, Hint, Location, RuleCategory, Severity, UnrealLinterConfig,
    WorkspaceContext,
};
use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};

use crate::{
    LINTER_NAME, RULE_UASSET_CIRCULAR_REF, RULE_UASSET_EDITOR_ONLY_REF,
    RULE_UASSET_EXCESSIVE_HARD_REFS, RULE_UASSET_INVALID_HEADER, RULE_UASSET_OBJECT_REDIRECTOR,
};

pub const PACKAGE_FILE_TAG_LE: u32 = 0x9E2A_83C1;
pub const PACKAGE_FILE_TAG_SWAPPED: u32 = 0xC183_2A9E;

mod layout;
use layout::{Legacy, PackageLayout, Ue4, Ue5};

const MAX_CUSTOM_VERSIONS: usize = 4_096;
const MAX_NAME_COUNT: usize = 250_000;
const MAX_IMPORT_COUNT: usize = 100_000;
const MAX_FSTRING_BYTES: usize = 65_536;

/// Parsed summary of an Unreal `.uasset` / `.umap` package header.
#[derive(Debug, Clone)]
pub struct UAssetHeader {
    pub legacy_file_version: i32,
    pub file_version_ue4: i32,
    pub file_version_ue5: i32,
    pub total_header_size: i32,
    pub package_name: String,
    pub package_flags: u32,
    pub name_count: usize,
    pub name_offset: usize,
    pub export_count: usize,
    pub export_offset: usize,
    pub import_count: usize,
    pub import_offset: usize,
    pub names: Vec<String>,
    /// False if the layout is unknown or the prefix does not cover both tables.
    pub import_table_complete: bool,
    pub imported_packages: BTreeSet<String>,
    pub has_object_redirector: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderParseError {
    TooShort,
    InvalidMagic(u32),
    UnsupportedLegacyVersion(i32),
    Truncated(&'static str),
    InvalidCount(&'static str),
}

impl std::fmt::Display for HeaderParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort => write!(f, "file is shorter than 4-byte Unreal package magic"),
            Self::InvalidMagic(m) => {
                write!(
                    f,
                    "invalid Unreal package magic `0x{m:08X}` (expected `0x9E2A83C1`)"
                )
            }
            Self::UnsupportedLegacyVersion(v) => {
                write!(f, "unsupported LegacyFileVersion `{v}`")
            }
            Self::Truncated(field) => write!(f, "truncated package header while reading `{field}`"),
            Self::InvalidCount(field) => write!(f, "out-of-range count/offset in `{field}`"),
        }
    }
}

struct PackageReader<'a> {
    input: Cursor<&'a [u8]>,
    endian: Endian,
}

impl<'a> PackageReader<'a> {
    fn new(bytes: &'a [u8], endian: Endian) -> Self {
        Self {
            input: Cursor::new(bytes),
            endian,
        }
    }

    // Only fixed-width values use BinRead. Validate lengths before consuming variable data.
    fn read<T: for<'b> BinRead<Args<'b> = ()>>(
        &mut self,
        field: &'static str,
    ) -> Result<T, HeaderParseError> {
        T::read_options(&mut self.input, self.endian, ())
            .map_err(|_| HeaderParseError::Truncated(field))
    }

    fn read_bytes(&mut self, n: usize, field: &'static str) -> Result<&'a [u8], HeaderParseError> {
        let start = usize::try_from(self.input.position())
            .map_err(|_| HeaderParseError::InvalidCount(field))?;
        let end = start
            .checked_add(n)
            .ok_or(HeaderParseError::InvalidCount(field))?;
        let slice = self
            .input
            .get_ref()
            .get(start..end)
            .ok_or(HeaderParseError::Truncated(field))?;
        self.input.set_position(end as u64);
        Ok(slice)
    }

    fn read_fstring(&mut self, field: &'static str) -> Result<String, HeaderParseError> {
        let raw_len = self.read::<i32>(field)?;
        if raw_len == 0 {
            return Ok(String::new());
        }
        if raw_len > 0 {
            let len =
                usize::try_from(raw_len).map_err(|_| HeaderParseError::InvalidCount(field))?;
            if len > MAX_FSTRING_BYTES {
                return Err(HeaderParseError::InvalidCount(field));
            }
            let raw = self.read_bytes(len, field)?;
            let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
            Ok(String::from_utf8_lossy(trimmed).into_owned())
        } else {
            let char_count = usize::try_from(raw_len.unsigned_abs())
                .map_err(|_| HeaderParseError::InvalidCount(field))?;
            let byte_len = char_count
                .checked_mul(2)
                .filter(|&n| n <= MAX_FSTRING_BYTES)
                .ok_or(HeaderParseError::InvalidCount(field))?;
            let raw = self.read_bytes(byte_len, field)?;
            let mut units = Vec::with_capacity(char_count);
            for &[b0, b1] in raw.as_chunks::<2>().0 {
                let u = if self.endian == Endian::Big {
                    u16::from_be_bytes([b0, b1])
                } else {
                    u16::from_le_bytes([b0, b1])
                };
                units.push(u);
            }
            if units.last() == Some(&0) {
                units.pop();
            }
            Ok(String::from_utf16_lossy(&units))
        }
    }
}

/// Parses an Unreal Engine 4/5 `.uasset` / `.umap` header from a bounded byte slice.
// rule-source: unreal/uasset-invalid-header header
pub fn parse_uasset_header(bytes: &[u8]) -> Result<UAssetHeader, HeaderParseError> {
    if bytes.len() < 4 {
        return Err(HeaderParseError::TooShort);
    }
    let raw_tag = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let endian = match raw_tag {
        PACKAGE_FILE_TAG_LE => Endian::Little,
        PACKAGE_FILE_TAG_SWAPPED => Endian::Big,
        other => return Err(HeaderParseError::InvalidMagic(other)),
    };

    let mut cur = PackageReader::new(&bytes[4..], endian);

    let legacy_file_version = cur.read::<i32>("LegacyFileVersion")?;
    let legacy = Legacy::new(legacy_file_version).ok_or(
        HeaderParseError::UnsupportedLegacyVersion(legacy_file_version),
    )?;
    let _legacy_ue3 = cur.read::<i32>("LegacyUE3Version")?;
    let file_version_ue4 = cur.read::<i32>("FileVersionUE4")?;
    let file_version_ue5 = if legacy.has_ue5_version() {
        cur.read::<i32>("FileVersionUE5")?
    } else {
        0
    };
    let layout = PackageLayout::new(Ue4(file_version_ue4), Ue5(file_version_ue5));
    let _file_version_licensee = cur.read::<i32>("FileVersionLicenseeUE4")?;

    // PACKAGE_SAVED_HASH moved TotalHeaderSize ahead of the custom versions.
    let total_header_size = if layout.has_saved_hash() {
        cur.read_bytes(20, "SavedHash")?;
        let size = cur.read::<i32>("TotalHeaderSize")?;
        skip_custom_versions(&mut cur, legacy)?;
        size
    } else {
        skip_custom_versions(&mut cur, legacy)?;
        cur.read::<i32>("TotalHeaderSize")?
    };
    let package_name = cur.read_fstring("PackageName")?;
    let package_flags = cur.read::<u32>("PackageFlags")?;

    let name_count = read_bounded_count(&mut cur, "NameCount", MAX_NAME_COUNT)?;
    let name_offset = read_nonneg_offset(&mut cur, "NameOffset")?;

    if layout.has_soft_object_paths() {
        let _soft_count = cur.read::<i32>("SoftObjectPathsCount")?;
        let _soft_offset = cur.read::<i32>("SoftObjectPathsOffset")?;
    }

    if layout.has_localization_id(package_flags) {
        let _loc_id = cur.read_fstring("LocalizationId")?;
    }

    if layout.has_gatherable_text() {
        let _gather_count = cur.read::<i32>("GatherableTextDataCount")?;
        let _gather_offset = cur.read::<i32>("GatherableTextDataOffset")?;
    }

    let export_count = read_bounded_count(&mut cur, "ExportCount", MAX_IMPORT_COUNT)?;
    let export_offset = read_nonneg_offset(&mut cur, "ExportOffset")?;
    let import_count = read_bounded_count(&mut cur, "ImportCount", MAX_IMPORT_COUNT)?;
    let import_offset = read_nonneg_offset(&mut cur, "ImportOffset")?;

    let names = parse_name_map(
        bytes,
        endian,
        name_offset,
        name_count,
        layout.has_name_hashes(),
    );

    let mut header = UAssetHeader {
        legacy_file_version,
        file_version_ue4,
        file_version_ue5,
        total_header_size,
        package_name,
        package_flags,
        name_count,
        name_offset,
        export_count,
        export_offset,
        import_count,
        import_offset,
        names,
        import_table_complete: import_count == 0,
        imported_packages: BTreeSet::new(),
        has_object_redirector: false,
    };
    if import_count > 0
        && header.names.len() == name_count
        && let Some(rows) = import_rows(&header, bytes, layout)
    {
        for row in rows {
            // Only the shared prefix contains the fields inspected here.
            let entry = PackageReader::new(row, endian).read::<ObjectImport>("Import")?;
            record_import_entry(
                &header.names,
                entry.class_package.index,
                entry.class_name.index,
                entry.object_name.index,
                &mut header.imported_packages,
                &mut header.has_object_redirector,
            );
        }
        header.import_table_complete = true;
    }
    Ok(header)
}

fn skip_custom_versions(
    cur: &mut PackageReader<'_>,
    legacy: Legacy,
) -> Result<(), HeaderParseError> {
    let Some(entry_size) = legacy.custom_version_size() else {
        return Ok(());
    };
    let count = read_bounded_count(cur, "CustomVersionCount", MAX_CUSTOM_VERSIONS)?;
    let total = count
        .checked_mul(entry_size)
        .ok_or(HeaderParseError::InvalidCount("CustomVersions"))?;
    let _ = cur.read_bytes(total, "CustomVersions")?;
    Ok(())
}

fn read_bounded_count(
    cur: &mut PackageReader<'_>,
    field: &'static str,
    max: usize,
) -> Result<usize, HeaderParseError> {
    let raw = cur.read::<i32>(field)?;
    let n = usize::try_from(raw).map_err(|_| HeaderParseError::InvalidCount(field))?;
    if n > max {
        return Err(HeaderParseError::InvalidCount(field));
    }
    Ok(n)
}

fn read_nonneg_offset(
    cur: &mut PackageReader<'_>,
    field: &'static str,
) -> Result<usize, HeaderParseError> {
    let raw = cur.read::<i32>(field)?;
    usize::try_from(raw).map_err(|_| HeaderParseError::InvalidCount(field))
}

fn parse_name_map(
    bytes: &[u8],
    endian: Endian,
    name_offset: usize,
    name_count: usize,
    has_hashes: bool,
) -> Vec<String> {
    if name_count == 0 || name_offset >= bytes.len() {
        return Vec::new();
    }
    let mut cur = PackageReader::new(&bytes[name_offset..], endian);
    let mut names = Vec::with_capacity(name_count.min(4096));
    for _ in 0..name_count {
        let Ok(name) = cur.read_fstring("NameMapEntry") else {
            break;
        };
        if has_hashes
            && (cur.read::<u16>("NonCasePreservingHash").is_err()
                || cur.read::<u16>("CasePreservingHash").is_err())
        {
            break;
        }
        names.push(name);
    }
    names
}

// FObjectImport serializes an extra FName and later a 32-bit optional flag.
fn import_rows<'a>(
    header: &UAssetHeader,
    bytes: &'a [u8],
    layout: PackageLayout,
) -> Option<std::slice::ChunksExact<'a, u8>> {
    let stride = layout.import_stride()?;
    let start = header.import_offset;
    let end = start.checked_add(header.import_count.checked_mul(stride)?)?;
    if start == 0
        || end > usize::try_from(header.total_header_size).ok()?
        || (header.export_offset > start && end > header.export_offset)
    {
        return None;
    }
    Some(bytes.get(start..end)?.chunks_exact(stride))
}

#[derive(BinRead)]
struct NameRef {
    index: i32,
    _number: i32,
}

#[derive(BinRead)]
struct ObjectImport {
    class_package: NameRef,
    class_name: NameRef,
    _outer_index: i32,
    object_name: NameRef,
}

fn record_import_entry(
    names: &[String],
    class_pkg_idx: i32,
    class_name_idx: i32,
    obj_name_idx: i32,
    imported_packages: &mut BTreeSet<String>,
    has_redirector: &mut bool,
) {
    if lookup_name(names, class_name_idx) == Some("ObjectRedirector") {
        *has_redirector = true;
    }
    for idx in [class_pkg_idx, obj_name_idx] {
        if let Some(name) = lookup_name(names, idx)
            && name.starts_with('/')
        {
            imported_packages.insert(name.to_string());
        }
    }
}

fn lookup_name(names: &[String], idx: i32) -> Option<&str> {
    let u = usize::try_from(idx).ok()?;
    names.get(u).map(String::as_str)
}

pub fn is_uasset_path(rel_path: &Utf8Path) -> bool {
    rel_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("uasset") || e.eq_ignore_ascii_case("umap"))
}

/// Converts a workspace-relative Content path (e.g. `Content/Maps/Main.umap`) into an Unreal
/// virtual package path (`/Game/Maps/Main`).
pub fn rel_path_to_game_package(rel_path: &Utf8Path) -> Option<String> {
    let norm = rel_path.as_str().replace('\\', "/");
    let after_content = norm
        .strip_prefix("Content/")
        .or_else(|| norm.split_once("/Content/").map(|(_, rhs)| rhs))?;
    let without_ext = after_content
        .strip_suffix(".uasset")
        .or_else(|| after_content.strip_suffix(".umap"))
        .unwrap_or(after_content);
    Some(format!("/Game/{without_ext}"))
}

fn has_editor_package_name(pkg: &str) -> bool {
    pkg.starts_with("/Engine/Editor")
        || pkg.starts_with("/Script/UnrealEd")
        || pkg.starts_with("/Script/BlueprintGraph")
        || (pkg.starts_with("/Script/") && pkg.ends_with("Editor"))
}

fn is_editor_content_path(rel_path: &Utf8Path) -> bool {
    let lower = rel_path.as_str().replace('\\', "/").to_ascii_lowercase();
    lower.contains("/developers/")
        || lower.contains("/editor/")
        || lower.contains("/editorutilities/")
        || lower.contains("/test/")
}

/// Workspace-level pure-Rust `.uasset`/`.umap` header analyzer (reads bounded prefixes only).
pub fn check_uasset_workspace(ctx: &WorkspaceContext, cfg: &UnrealLinterConfig) -> Vec<Diagnostic> {
    if !cfg.check_uasset {
        return Vec::new();
    }

    let mut diagnostics = Vec::new();
    let mut pkg_to_rel: HashMap<String, String> = HashMap::new();
    let mut pkg_imports: HashMap<String, BTreeSet<String>> = HashMap::new();

    for file in &ctx.files {
        if !is_uasset_path(&file.rel_path) {
            continue;
        }
        let Ok(prefix) = ctx
            .fs
            .read_prefix(&file.rel_path, cfg.uasset_max_header_read_bytes)
        else {
            continue;
        };

        let header = match parse_uasset_header(&prefix) {
            Ok(h) => h,
            Err(err) => {
                diagnostics.push(
                    Diagnostic::new(
                        RULE_UASSET_INVALID_HEADER,
                        LINTER_NAME,
                        Severity::Error,
                        format!("Invalid Unreal asset header in `{}`: {err}", file.rel_path),
                        Location::file(file.rel_path.clone()),
                    )
                    .with_category(RuleCategory::Correctness)
                    .with_confidence(Confidence::High)
                    .with_hint(Hint::new(
                        "Verify the asset was not corrupted by Git LFS/Perforce text-mode mangling or a failed save.",
                    )),
                );
                continue;
            }
        };

        inspect_single_asset(&file.rel_path, &header, cfg, &mut diagnostics);

        if let Some(game_pkg) = rel_path_to_game_package(&file.rel_path) {
            let mut hard_deps = BTreeSet::new();
            for dep in &header.imported_packages {
                if dep.starts_with("/Game/") && dep != &game_pkg {
                    hard_deps.insert(dep.clone());
                }
            }
            pkg_to_rel.insert(game_pkg.clone(), file.rel_path.to_string());
            pkg_imports.insert(game_pkg, hard_deps);
        }
    }

    detect_uasset_cycles(&pkg_to_rel, &pkg_imports, &mut diagnostics);
    diagnostics
}

fn inspect_single_asset(
    rel_path: &Utf8Path,
    header: &UAssetHeader,
    cfg: &UnrealLinterConfig,
    diagnostics: &mut Vec<Diagnostic>,
) {
    // rule-source: unreal/uasset-object-redirector header
    if cfg.forbid_object_redirectors && header.has_object_redirector {
        diagnostics.push(
            Diagnostic::new(
                RULE_UASSET_OBJECT_REDIRECTOR,
                LINTER_NAME,
                Severity::Warning,
                format!("Asset `{rel_path}` imports an `ObjectRedirector`"),
                Location::file(rel_path.to_path_buf()),
            )
            .with_category(RuleCategory::Hygiene)
            .with_confidence(Confidence::Medium)
            .with_hint(Hint::new(
                "Verify the reference in Unreal Editor before running Fix Up Redirectors.",
            )),
        );
    }

    // rule-source: unreal/uasset-excessive-hard-refs header
    let game_imports: Vec<&String> = header
        .imported_packages
        .iter()
        .filter(|p| p.starts_with("/Game/"))
        .collect();
    if game_imports.len() > cfg.uasset_max_hard_imports {
        diagnostics.push(
            Diagnostic::new(
                RULE_UASSET_EXCESSIVE_HARD_REFS,
                LINTER_NAME,
                Severity::Warning,
                format!(
                    "Asset `{rel_path}` has {} hard `/Game/` package references (budget: {})",
                    game_imports.len(),
                    cfg.uasset_max_hard_imports
                ),
                Location::file(rel_path.to_path_buf()),
            )
            .with_category(RuleCategory::Performance)
            .with_confidence(Confidence::Medium)
            .with_hint(Hint::new(
                "Convert heavy Blueprint/DataAsset hard references to `TSoftObjectPtr` / Soft Object References to avoid synchronous CDO memory spikes.",
            )),
        );
    }

    // rule-source: unreal/uasset-editor-only-ref header
    if cfg.report_editor_imports && !is_editor_content_path(rel_path) {
        let editor_deps: Vec<&str> = header
            .imported_packages
            .iter()
            .filter(|p| has_editor_package_name(p))
            .map(String::as_str)
            .collect();
        if !editor_deps.is_empty() {
            diagnostics.push(
                Diagnostic::new(
                    RULE_UASSET_EDITOR_ONLY_REF,
                    LINTER_NAME,
                    Severity::Hint,
                    format!(
                        "Asset header `{rel_path}` imports editor-like package(s): {}",
                        editor_deps.join(", ")
                    ),
                    Location::file(rel_path.to_path_buf()),
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::Low)
                .with_hint(Hint::new(
                    "Check the target cook and package imports before changing the asset. Names alone do not establish runtime use or target availability.",
                )),
            );
        }
    }
}

// rule-source: unreal/uasset-circular-reference tarjan
fn detect_uasset_cycles(
    pkg_to_rel: &HashMap<String, String>,
    pkg_imports: &HashMap<String, BTreeSet<String>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut graph = DiGraph::<String, ()>::new();
    let mut idx_map: HashMap<String, NodeIndex> = HashMap::new();

    let mut sorted_pkgs: Vec<&String> = pkg_to_rel.keys().collect();
    sorted_pkgs.sort();
    for pkg in sorted_pkgs {
        idx_map.insert(pkg.clone(), graph.add_node(pkg.clone()));
    }

    for (src, deps) in pkg_imports {
        let Some(&src_idx) = idx_map.get(src) else {
            continue;
        };
        for dep in deps {
            if let Some(&dst_idx) = idx_map.get(dep) {
                graph.add_edge(src_idx, dst_idx, ());
            }
        }
    }

    for scc in tarjan_scc(&graph) {
        if scc.len() <= 1 {
            continue;
        }
        let mut cycle_pkgs: Vec<String> = scc
            .iter()
            .filter_map(|&n| graph.node_weight(n).cloned())
            .collect();
        cycle_pkgs.sort();
        let Some(first_pkg) = cycle_pkgs.first() else {
            continue;
        };
        let Some(first_rel) = pkg_to_rel.get(first_pkg) else {
            continue;
        };
        diagnostics.push(
            Diagnostic::new(
                RULE_UASSET_CIRCULAR_REF,
                LINTER_NAME,
                Severity::Error,
                format!(
                    "Circular hard-reference cycle between Unreal assets: {}",
                    cycle_pkgs.join(" -> ")
                ),
                Location::file(first_rel.clone()),
            )
            .with_category(RuleCategory::Architecture)
            .with_confidence(Confidence::High)
            .with_hint(Hint::new(
                "Break circular `.uasset` hard references using Blueprint Interfaces, Gameplay Tags, or Soft Object References to prevent cook stalls and CDO load cycles.",
            )),
        );
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn parse_uasset_header_never_panics_on_arbitrary_bytes() {
        let data: [u8; 64] = kani::any();
        let _ = parse_uasset_header(&data);
    }
}

#[cfg(test)]
mod tests {
    mod structured;

    use lintpile_core::UnrealLinterConfig;
    use lintpile_test_support::workspace;
    use proptest::prelude::*;

    use super::*;

    /// Synthesizes a valid minimal UE5 `FPackageFileSummary` + `NameMap` for unit testing.
    fn build_synthetic_ue5_uasset(
        package_name: &str,
        names: &[&str],
        imports: &[(i32, i32)],
    ) -> Vec<u8> {
        build_asset(package_name, names, imports, 522, 1008, 40)
    }

    // Fixtures pin row widths independently of the reader's version gates.
    fn build_asset(
        package_name: &str,
        names: &[&str],
        imports: &[(i32, i32)],
        ue4: i32,
        ue5: i32,
        width: usize,
    ) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&PACKAGE_FILE_TAG_LE.to_le_bytes());
        let legacy: i32 = if ue5 == 0 { -7 } else { -8 };
        for value in [legacy, 0, ue4] {
            buf.extend_from_slice(&value.to_le_bytes());
        }
        if ue5 != 0 {
            buf.extend_from_slice(&ue5.to_le_bytes());
        }
        buf.extend_from_slice(&[0; 4]); // Licensee
        if ue5 >= 1016 {
            buf.extend_from_slice(&[0xff; 20]); // SavedHash
        } else {
            buf.extend_from_slice(&[0; 4]); // Custom version count
        }

        let total_header_size_pos = buf.len();
        buf.extend_from_slice(&0i32.to_le_bytes()); // TotalHeaderSize placeholder

        if ue5 >= 1016 {
            buf.extend_from_slice(&[0; 4]); // Custom version count
        }
        write_fstring(&mut buf, package_name);
        buf.extend_from_slice(&0u32.to_le_bytes()); // PackageFlags

        buf.extend_from_slice(&i32::try_from(names.len()).unwrap().to_le_bytes()); // NameCount
        let name_offset_pos = buf.len();
        buf.extend_from_slice(&0i32.to_le_bytes()); // NameOffset placeholder

        if ue5 >= 1008 {
            buf.extend_from_slice(&[0; 8]); // SoftObjectPathsCount/Offset
        }
        // LocalizationId (UE4 >= 516)
        write_fstring(&mut buf, "");
        // GatherableTextDataCount/Offset (UE4 >= 459)
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        // ExportCount/ExportOffset
        buf.extend_from_slice(&1i32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        // ImportCount/ImportOffset
        buf.extend_from_slice(&i32::try_from(imports.len()).unwrap().to_le_bytes());
        let import_offset_pos = buf.len();
        buf.extend_from_slice(&0i32.to_le_bytes());

        let name_offset = i32::try_from(buf.len()).unwrap();
        buf[name_offset_pos..name_offset_pos + 4].copy_from_slice(&name_offset.to_le_bytes());

        for name in names {
            write_fstring(&mut buf, name);
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
        }

        let import_offset = i32::try_from(buf.len()).unwrap();
        buf[import_offset_pos..import_offset_pos + 4].copy_from_slice(&import_offset.to_le_bytes());
        for &(class, object) in imports {
            let fields = [-1, 0, class, 0, 0, object, 0, 0, 0, 0];
            for field in &fields[..width / 4] {
                buf.extend_from_slice(&field.to_le_bytes());
            }
        }
        let total_size = i32::try_from(buf.len()).unwrap();
        buf[total_header_size_pos..total_header_size_pos + 4]
            .copy_from_slice(&total_size.to_le_bytes());
        buf
    }

    fn write_fstring(buf: &mut Vec<u8>, s: &str) {
        if s.is_empty() {
            buf.extend_from_slice(&0i32.to_le_bytes());
            return;
        }
        let len = i32::try_from(s.len() + 1).unwrap();
        buf.extend_from_slice(&len.to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
    }

    #[test]
    fn swapped_ue4_summary_preserves_field_errors_and_byte_order() {
        // Encode independently of binrw and omit the UE5 word.
        let mut bytes = PACKAGE_FILE_TAG_LE.to_be_bytes().to_vec();
        bytes.extend_from_slice(&(-7_i32).to_be_bytes());
        bytes.extend_from_slice(&864_i32.to_be_bytes());
        bytes.extend_from_slice(&522_i32.to_be_bytes());
        assert_eq!(
            parse_uasset_header(&bytes).unwrap_err(),
            HeaderParseError::Truncated("FileVersionLicenseeUE4")
        );
        bytes.extend_from_slice(&0_i32.to_be_bytes()); // Licensee
        bytes.extend_from_slice(&0_i32.to_be_bytes()); // Custom version count
        bytes.extend_from_slice(&128_i32.to_be_bytes());
        bytes.extend_from_slice(&(-2_i32).to_be_bytes()); // UTF-16 with terminator
        bytes.extend_from_slice(&[0, b'A', 0, 0]);
        bytes.resize(128, 0);
        let header = parse_uasset_header(&bytes).unwrap();
        assert_eq!(header.file_version_ue4, 522);
        assert_eq!(header.file_version_ue5, 0);
        assert_eq!(header.total_header_size, 128);
        assert_eq!(header.package_name, "A");
    }

    #[derive(binrw::BinWrite)]
    struct VersionFixture {
        tag: u32,
        legacy: i32,
        ue3: i32,
        ue4: i32,
        ue5: i32,
        licensee: i32,
    }

    #[test]
    fn saved_hash_precedes_header_size_and_custom_versions() {
        use binrw::BinWrite;
        use Layout::{Legacy, SavedHash};
        #[derive(Clone, Copy)]
        enum Layout {
            Legacy,
            SavedHash,
        }

        // Pin wire values independently of the parser's thresholds.
        for (ue5, layout) in [(1015, Legacy), (1016, SavedHash), (1018, SavedHash)] {
            let mut output = Cursor::new(Vec::new());
            VersionFixture {
                tag: PACKAGE_FILE_TAG_LE,
                legacy: -9,
                ue3: 864,
                ue4: 522,
                ue5,
                licensee: 0,
            }
            .write_le(&mut output)
            .unwrap();
            let mut bytes = output.into_inner();
            let size = 512_i32.to_le_bytes();
            if matches!(layout, SavedHash) {
                bytes.extend_from_slice(&[0xff; 20]);
                assert_eq!(
                    parse_uasset_header(&bytes[..bytes.len() - 1]).unwrap_err(),
                    HeaderParseError::Truncated("SavedHash")
                );
                bytes.extend_from_slice(&size);
            }
            bytes.extend_from_slice(&1_i32.to_le_bytes());
            bytes.extend_from_slice(&[0xab; 20]);
            if matches!(layout, Legacy) {
                bytes.extend_from_slice(&size);
            }
            write_fstring(&mut bytes, "/Game/Maps/Sample");
            bytes.resize(512, 0);
            let header = parse_uasset_header(&bytes).unwrap();
            assert_eq!(header.total_header_size, 512);
            assert_eq!(header.package_name, "/Game/Maps/Sample");
        }
    }

    #[test]
    fn import_tail_is_not_the_next_row() {
        for (ue4, ue5, width) in [(519, 0, 28), (520, 0, 36), (522, 1002, 36), (522, 1003, 40)] {
            let raw = build_asset(
                "/Game/A",
                &["/Game/Decoy", "Class", "ObjectRedirector", "/Game/Real"],
                &[(1, 1), (2, 3)],
                ue4,
                ue5,
                width,
            );
            let header = parse_uasset_header(&raw).unwrap();
            assert_eq!(
                header.imported_packages,
                BTreeSet::from(["/Game/Real".into()])
            );
            assert!(header.import_table_complete && header.has_object_redirector);
            let short = parse_uasset_header(&raw[..raw.len() - 1]).unwrap();
            assert!(!short.import_table_complete && short.imported_packages.is_empty());
        }
    }

    #[test]
    fn later_summary_fields_do_not_imply_a_known_import_width() {
        for (ue5, known) in [(1018, true), (1019, false)] {
            let bytes = build_asset(
                "/Game/A",
                &["ObjectRedirector", "/Game/B"],
                &[(0, 1)],
                522,
                ue5,
                40,
            );
            let header = parse_uasset_header(&bytes).unwrap();
            assert_eq!(header.file_version_ue5, ue5);
            assert_eq!(header.import_count, 1);
            assert_eq!(header.import_table_complete, known);
            assert_eq!(header.has_object_redirector, known);
            assert_eq!(header.imported_packages.contains("/Game/B"), known);
        }
    }

    #[test]
    fn only_filter_editor_only_omits_the_localization_id() {
        for (flags, localized) in [
            (0_u32, true),
            (0x40, true),
            (0x8000_0000, false),
            (0x8000_0040, false),
        ] {
            // UE4 summary without a UE5 version word. Pin a nonzero export count after the optional string.
            let mut bytes = PACKAGE_FILE_TAG_LE.to_le_bytes().to_vec();
            for word in [-7_i32, 0, 522, 0, 0, 512] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
            write_fstring(&mut bytes, "/Game/A");
            bytes.extend_from_slice(&flags.to_le_bytes());
            bytes.extend_from_slice(&[0; 8]);
            if localized {
                write_fstring(&mut bytes, "en");
            }
            bytes.extend_from_slice(&[0; 8]);
            bytes.extend_from_slice(&7_i32.to_le_bytes());
            bytes.extend_from_slice(&[0; 12]);
            let header = parse_uasset_header(&bytes).unwrap();
            assert_eq!(header.package_flags, flags);
            assert_eq!(header.file_version_ue5, 0);
            assert_eq!(header.export_count, 7);
            assert!(header.import_table_complete);
        }
    }

    #[test]
    fn incomplete_imports_do_not_publish_a_partial_graph() {
        let mut raw =
            build_synthetic_ue5_uasset("/Game/A", &["ObjectRedirector", "/Game/B"], &[(0, 1); 2]);
        let full = parse_uasset_header(&raw).unwrap();
        assert!(full.import_table_complete && full.has_object_redirector);
        let check = |bytes: &[u8]| {
            let header = parse_uasset_header(bytes).unwrap();
            assert!(!header.import_table_complete);
            assert!(!header.has_object_redirector);
            assert!(header.imported_packages.is_empty());
        };
        check(&raw[..raw.len() - 1]);
        raw[12..16].copy_from_slice(&523_i32.to_le_bytes());
        check(&raw);
    }

    #[test]
    fn unused_names_are_neither_imports_nor_redirectors() {
        let raw = build_synthetic_ue5_uasset(
            "/Game/A",
            &["/Game/B", "/Script/UnrealEd", "ObjectRedirector"],
            &[],
        );
        let header = parse_uasset_header(&raw).unwrap();
        assert!(header.imported_packages.is_empty());
        assert!(!header.has_object_redirector);
    }

    #[test]
    fn parses_ue5_uasset_and_detects_redirector_editor_ref_and_cycle() {
        let asset_a = build_synthetic_ue5_uasset(
            "/Game/Characters/BP_Hero",
            &[
                "/Game/Characters/BP_Hero",
                "/Game/Weapons/BP_Rifle",
                "/Script/UnrealEd",
                "ObjectRedirector",
            ],
            &[(3, 1), (-1, 2)],
        );
        let asset_b = build_synthetic_ue5_uasset(
            "/Game/Weapons/BP_Rifle",
            &["/Game/Weapons/BP_Rifle", "/Game/Characters/BP_Hero"],
            &[(-1, 1)],
        );
        let corrupt = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00];

        let ws = workspace([
            ("Content/Characters/BP_Hero.uasset", asset_a),
            ("Content/Weapons/BP_Rifle.uasset", asset_b),
            ("Content/Broken.uasset", corrupt),
        ]);
        let diags = check_uasset_workspace(&ws, &UnrealLinterConfig::default());
        let ids: Vec<&str> = diags.iter().map(|d| d.rule_id.as_str()).collect();
        assert!(ids.contains(&RULE_UASSET_OBJECT_REDIRECTOR), "ids={ids:?}");
        assert!(!ids.contains(&RULE_UASSET_EDITOR_ONLY_REF), "ids={ids:?}");
        assert!(ids.contains(&RULE_UASSET_CIRCULAR_REF), "ids={ids:?}");
        assert!(ids.contains(&RULE_UASSET_INVALID_HEADER), "ids={ids:?}");

        let config = UnrealLinterConfig {
            report_editor_imports: true,
            ..UnrealLinterConfig::default()
        };
        let opted_in = check_uasset_workspace(&ws, &config);
        let mut candidates = opted_in
            .iter()
            .filter(|d| d.rule_id == RULE_UASSET_EDITOR_ONLY_REF);
        let candidate = candidates.next().unwrap();
        assert!(candidates.next().is_none());
        assert_eq!(candidate.severity, Severity::Hint);
        assert_eq!(candidate.confidence, Confidence::Low);
        assert!(candidate
            .message
            .ends_with("imports editor-like package(s): /Script/UnrealEd"));
        assert_eq!(opted_in.len(), diags.len() + 1);
    }

    #[test]
    fn importing_the_redirector_class_is_not_a_redirector_instance() {
        let raw = build_synthetic_ue5_uasset("/Game/A", &["Class", "ObjectRedirector"], &[(0, 1)]);
        let header = parse_uasset_header(&raw).unwrap();
        assert!(header.import_table_complete);
        assert!(!header.has_object_redirector);
    }

    proptest! {
        #[test]
        fn uasset_header_parser_never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = parse_uasset_header(&bytes);
        }
    }
}
