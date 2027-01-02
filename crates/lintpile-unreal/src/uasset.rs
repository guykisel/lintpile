//! Pure-Rust, header-only `.uasset` / `.umap` static package analyzer (zero Unreal Editor boot).
//!
//! Parse at most `uasset_max_header_read_bytes` (default 512 KiB) from selected
//! bytes or a bounded workspace read. Never retain the package or name table.
//!
//! Parses `FPackageFileSummary` (UE4 & UE5), `NameMap`, and `ImportMap` with strictly
//! bounds-checked arithmetic, a bounded Kani harness and property tests
//! to detect:
//! - Corrupt or truncated `.uasset` / `.umap` package headers
//! - Imports with an `ObjectRedirector` class
//! - Editor-like import names for optional review (not runtime dependencies)
//! - Excessive hard package imports (CDO / Blueprint resident-memory bloat)
//! - Import cycles across workspace `.uasset` / `.umap` packages (Kosaraju SCC)

use std::collections::{BTreeMap, BTreeSet, HashMap};

use binrw::{io::Cursor, BinRead, Endian};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::package::{Imports, PackageImports};
use lintpile_core::{
    coverage::Coverage,
    graph::{Edge, Guard},
    Confidence, Diagnostic, Hint, Inventory, LintpileConfig, Location, RuleCategory, Severity,
    UnrealLinterConfig, WorkspaceAnalysis, WorkspaceContext, WorkspacePass,
};
use petgraph::algo::kosaraju_scc;
use petgraph::graph::DiGraph;

use crate::{
    LINTER_NAME, RULE_UASSET_CIRCULAR_REF, RULE_UASSET_EDITOR_ONLY_REF,
    RULE_UASSET_EXCESSIVE_HARD_REFS, RULE_UASSET_INVALID_HEADER, RULE_UASSET_OBJECT_REDIRECTOR,
};

use lintpile_formats::PackageOrder;
pub use lintpile_formats::{PACKAGE_FILE_TAG_LE, PACKAGE_FILE_TAG_SWAPPED};

pub mod cycles;
mod layout;
mod mounts;
pub use mounts::rel_path_to_game_package;
mod prefix;
mod registrations;
pub mod registry;
mod soft;
use layout::{CustomVersions, Legacy, PackageLayout, Ue4, Ue5};
pub use prefix::PackageTable;
pub use soft::soft_package_references;

const MAX_CUSTOM_VERSIONS: usize = 4_096;
const MAX_NAME_COUNT: usize = 250_000;
const MAX_IMPORT_COUNT: usize = 100_000;
// Distinct numbers can expand one long name-map stem into thousands
// of owned paths. Bound cumulative numbered package bytes per table.
const MAX_NUMBERED_IMPORT_BYTES: usize = 8 * 1024 * 1024;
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
    /// False for unknown layouts, short tables, negative import name
    /// numbers or numbered package expansion beyond the reader budget.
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

fn summary(
    bytes: &[u8],
) -> Result<(UAssetHeader, PackageReader<'_>, PackageLayout), HeaderParseError> {
    let (tag, body) = bytes
        .split_first_chunk::<4>()
        .ok_or(HeaderParseError::TooShort)?;
    let raw_tag = u32::from_le_bytes(*tag);
    let endian = match PackageOrder::from_tag(raw_tag) {
        Some(PackageOrder::Little) => Endian::Little,
        Some(PackageOrder::Big) => Endian::Big,
        None => return Err(HeaderParseError::InvalidMagic(raw_tag)),
    };
    let mut cur = PackageReader::new(body, endian);

    let legacy_file_version = cur.read::<i32>("LegacyFileVersion")?;
    let legacy = Legacy::new(legacy_file_version).ok_or(
        HeaderParseError::UnsupportedLegacyVersion(legacy_file_version),
    )?;
    if legacy.has_ue3_version() {
        cur.read::<i32>("LegacyUE3Version")?;
    }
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

    let header = UAssetHeader {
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
        names: Vec::new(),
        import_table_complete: import_count == 0,
        imported_packages: BTreeSet::new(),
        has_object_redirector: false,
    };
    Ok((header, cur, layout))
}

/// Parses an Unreal Engine 4/5 `.uasset` / `.umap` header from a bounded byte slice.
// rule-source: unreal/uasset-invalid-header header
pub fn parse_uasset_header(bytes: &[u8]) -> Result<UAssetHeader, HeaderParseError> {
    let (mut header, cur, layout) = summary(bytes)?;
    let endian = cur.endian;
    header.names = parse_name_map(bytes, endian, &header, layout);
    if header.import_count > 0
        && header.names.len() == header.name_count
        && let Some((range, stride)) = import_range(&header, layout)
        && let Some(rows) = bytes.get(range)
    {
        let mut imports = Imports::default();
        let mut remaining = MAX_NUMBERED_IMPORT_BYTES;
        for row in rows.chunks_exact(stride) {
            // Only the shared prefix contains the fields inspected here.
            let entry = PackageReader::new(row, endian).read::<ObjectImport>("Import")?;
            if entry
                .record(&header.names, &mut imports, &mut remaining)
                .is_none()
            {
                return Ok(header);
            }
        }
        header.imported_packages = imports.imported_packages;
        header.has_object_redirector = imports.has_object_redirector;
        header.import_table_complete = true;
    }
    Ok(header)
}

fn skip_custom_versions(
    cur: &mut PackageReader<'_>,
    legacy: Legacy,
) -> Result<(), HeaderParseError> {
    let Some(format) = legacy.custom_versions() else {
        return Ok(());
    };
    let count = read_bounded_count(cur, "CustomVersionCount", MAX_CUSTOM_VERSIONS)?;
    let entry_size = match format {
        CustomVersions::EnumTags => 8,   // Tag and version
        CustomVersions::Optimized => 20, // GUID and version
        CustomVersions::NamedGuids => {
            // Each GUID and version is followed by its own variable-width FString.
            for _ in 0..count {
                cur.read_bytes(20, "CustomVersions")?;
                cur.read_fstring("CustomVersionName")?;
            }
            return Ok(());
        }
    };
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
    header: &UAssetHeader,
    layout: PackageLayout,
) -> Vec<String> {
    let name_count = header.name_count;
    let name_offset = header.name_offset;
    let has_hashes = layout.has_name_hashes();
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
fn import_range(
    header: &UAssetHeader,
    layout: PackageLayout,
) -> Option<(std::ops::Range<usize>, usize)> {
    let stride = layout.import_stride()?;
    let start = header.import_offset;
    let end = start.checked_add(header.import_count.checked_mul(stride)?)?;
    if start == 0
        || end > usize::try_from(header.total_header_size).ok()?
        || (header.export_offset > start && end > header.export_offset)
    {
        return None;
    }
    Some((start..end, stride))
}

#[derive(BinRead)]
struct NameRef {
    index: i32,
    number: i32,
}

#[derive(BinRead)]
struct ObjectImport {
    class_package: NameRef,
    class_name: NameRef,
    _outer_index: i32,
    object_name: NameRef,
}

impl NameRef {
    fn package(stem: &str, number: u32, remaining: &mut usize) -> Option<String> {
        // FName stores zero for no suffix, otherwise external number + 1.
        Some(if let Some(suffix) = number.checked_sub(1) {
            let name = format!("{stem}_{suffix}");
            *remaining = remaining.checked_sub(name.len())?;
            name
        } else {
            stem.to_owned()
        })
    }

    fn stem(self, names: &[String]) -> Option<&str> {
        names
            .get(usize::try_from(self.index).ok()?)
            .map(String::as_str)
    }
}

impl ObjectImport {
    fn record(self, names: &[String], imports: &mut Imports, remaining: &mut usize) -> Option<()> {
        if self.class_name.number < 0 {
            return None;
        }
        if self.class_name.number == 0 && self.class_name.stem(names) == Some("ObjectRedirector") {
            imports.has_object_redirector = true;
        }
        for reference in [self.class_package, self.object_name] {
            let number = u32::try_from(reference.number).ok()?;
            let Some(stem) = reference.stem(names).filter(|name| name.starts_with('/')) else {
                continue;
            };
            let package = NameRef::package(stem, number, remaining)?;
            imports.imported_packages.insert(package);
        }
        Some(())
    }
}

pub fn is_uasset_path(rel_path: &Utf8Path) -> bool {
    rel_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("uasset") || e.eq_ignore_ascii_case("umap"))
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

enum Refusal {
    Invalid(HeaderParseError),
    MissingNames,
    Incomplete,
}
type Observation = Result<Imports, Refusal>;

fn imports(prefix: &[u8], reuse: Option<&PackageImports>) -> Observation {
    let extract = || extract_imports(prefix);
    match reuse {
        Some(cache) => cache.observe(prefix, extract),
        None => extract(),
    }
}

fn extract_imports(prefix: &[u8]) -> Observation {
    let _span = tracing::info_span!("lintpile::package_imports").entered();
    let header = match parse_uasset_header(prefix) {
        Err(error) => return Err(Refusal::Invalid(error)),
        Ok(header) if !header.import_table_complete && header.names.len() < header.name_count => {
            return Err(Refusal::MissingNames)
        }
        Ok(header) if !header.import_table_complete => return Err(Refusal::Incomplete),
        Ok(header) => header,
    };
    Ok(Imports {
        imported_packages: header.imported_packages,
        has_object_redirector: header.has_object_redirector,
    })
}

/// Decide once, before selected bytes can reach `observe`. The same decisions
/// govern fallback reads, inventory obligations and reporting in `finish`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Demand {
    validate: bool,
    cycles: bool,
    imports: ImportChecks,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ImportChecks {
    budget: Option<usize>,
    redirectors: bool,
    editor: bool,
}

pub(super) fn cycles_enabled(config: &LintpileConfig) -> bool {
    config
        .effective_severity(RULE_UASSET_CIRCULAR_REF, Severity::Error)
        .is_some()
}

impl Demand {
    fn configured(config: &LintpileConfig) -> Self {
        let cfg = &config.linters.unreal;
        let enabled = |id, default| config.effective_severity(id, default).is_some();
        Self {
            validate: enabled(RULE_UASSET_INVALID_HEADER, Severity::Error),
            cycles: cycles_enabled(config),
            imports: ImportChecks {
                budget: enabled(RULE_UASSET_EXCESSIVE_HARD_REFS, Severity::Warning)
                    .then_some(cfg.uasset_max_hard_imports),
                redirectors: cfg.forbid_object_redirectors
                    && enabled(RULE_UASSET_OBJECT_REDIRECTOR, Severity::Warning),
                editor: cfg.report_editor_imports
                    && enabled(RULE_UASSET_EDITOR_ONLY_REF, Severity::Hint),
            },
        }
    }
}

pub(super) struct PackagePass<'a> {
    demand: Demand,
    config: &'a LintpileConfig,
    reuse: Option<PackageImports>,
    observed: std::sync::Mutex<HashMap<Utf8PathBuf, Observation>>,
}

impl<'a> PackagePass<'a> {
    pub(super) fn new(config: &'a LintpileConfig) -> Option<Self> {
        let demand = Demand::configured(config);
        (demand != Demand::default()).then(|| Self {
            demand,
            config,
            observed: std::sync::Mutex::default(),
            reuse: None,
        })
    }
}

impl WorkspacePass for PackagePass<'_> {
    fn attach_package_imports(&mut self, imports: PackageImports) {
        self.reuse = Some(imports);
    }

    fn observe(&self, path: &Utf8Path, bytes: &[u8]) {
        if is_uasset_path(path) {
            let prefix = &bytes[..bytes
                .len()
                .min(self.config.linters.unreal.uasset_max_header_read_bytes)];
            let result = imports(prefix, self.reuse.as_ref());
            let mut observed = self
                .observed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            observed.insert(path.to_owned(), result);
        }
    }

    fn finish(self: Box<Self>, ctx: &WorkspaceContext) -> WorkspaceAnalysis {
        let observed = self
            .observed
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        analyze(ctx, self.config, observed, self.reuse.as_ref(), self.demand)
    }
}

/// Workspace-level pure-Rust `.uasset`/`.umap` header analyzer (reads bounded prefixes only).
pub fn check_uasset_workspace(ctx: &WorkspaceContext, cfg: &UnrealLinterConfig) -> Vec<Diagnostic> {
    if !cfg.check_uasset {
        return Vec::new();
    }
    let mut config = LintpileConfig::default();
    config.linters.unreal = cfg.clone();
    analyze(
        ctx,
        &config,
        HashMap::new(),
        None,
        Demand::configured(&config),
    )
    .diagnostics
}

fn analyze(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    observed: HashMap<Utf8PathBuf, Observation>,
    reuse: Option<&PackageImports>,
    demand: Demand,
) -> WorkspaceAnalysis {
    let (mut result, packages) = collect_packages(ctx, config, observed, reuse, demand);
    if demand.cycles {
        detect_uasset_cycles(&packages, &mut result.diagnostics);
    }
    result
}

/// Explicit query of the selected loose packages, independent of diagnostic switches.
/// Registrations supply identities only. Keep non-self imports between known providers
/// with complete tables, and propagate missing evidence to both traversal directions.
pub fn package_import_graph(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
) -> lintpile_core::graph::ConditionalGraph<String, cycles::Dependency, ()> {
    let (result, packages) = collect_packages(
        ctx,
        config,
        HashMap::new(),
        None,
        Demand {
            cycles: true,
            ..Demand::default()
        },
    );
    let edges = packages.iter().flat_map(|(from, package)| {
        package
            .imports
            .iter()
            .filter(|to| packages.contains_key(*to))
            .map(move |to| Edge {
                from: from.clone(),
                to: to.clone(),
                kind: cycles::Dependency::HeaderImport,
                guard: Guard::Always,
                site: Location::file(package.path),
            })
    });
    lintpile_core::graph::ConditionalGraph::new(result.inventory, edges)
}

fn collect_packages<'a>(
    ctx: &'a WorkspaceContext,
    config: &LintpileConfig,
    mut observed: HashMap<Utf8PathBuf, Observation>,
    reuse: Option<&PackageImports>,
    demand: Demand,
) -> (WorkspaceAnalysis, BTreeMap<String, Package<'a>>) {
    let cfg = &config.linters.unreal;
    let mut result = WorkspaceAnalysis::default();
    let ImportChecks {
        budget,
        redirectors,
        editor,
    } = demand.imports;
    let mut identities = if demand.cycles {
        mounts::identities(ctx, config, &mut result)
    } else {
        BTreeMap::new()
    };
    let mut packages = BTreeMap::new();

    for file in &ctx.files {
        if !is_uasset_path(&file.rel_path) {
            continue;
        }
        // An invalid header is a result, not permission to read the file again.
        let observation = observed.remove(&file.rel_path).or_else(|| {
            if file.metadata.is_symlink {
                return None;
            }
            prefix::observe_imports(cfg.uasset_max_header_read_bytes, reuse, |limit| {
                ctx.fs.read_prefix(&file.rel_path, limit).ok()
            })
        });
        let package = identities.remove(file.rel_path.as_path());
        let review_editor = editor && !is_editor_content_path(&file.rel_path);
        let needs_imports = budget.is_some() || redirectors || package.is_some() || review_editor;
        let observation = if demand.validate {
            result.require(&file.rel_path, "unreal/package-header/v1", observation)
        } else {
            observation
        };
        let imports = match observation {
            Some(Ok(imports)) => Some(imports),
            Some(Err(Refusal::Invalid(err))) if demand.validate => {
                result
                    .diagnostics
                    .push(invalid_header(&file.rel_path, &err));
                None
            }
            _ => None,
        };
        if !needs_imports {
            continue;
        }
        let Some(header) = result.require(&file.rel_path, "unreal/import-table/v1", imports) else {
            continue;
        };
        inspect_single_asset(
            &file.rel_path,
            &header,
            redirectors,
            budget,
            review_editor,
            &mut result.diagnostics,
        );

        if let Some(name) = package {
            let mut imports = header.imported_packages;
            imports.remove(&name);
            packages.insert(
                name,
                Package {
                    path: &file.rel_path,
                    imports,
                },
            );
        }
    }

    (result, packages)
}

fn invalid_header(path: &Utf8Path, err: &HeaderParseError) -> Diagnostic {
    Diagnostic::new(
        RULE_UASSET_INVALID_HEADER,
        LINTER_NAME,
        Severity::Error,
        format!("Invalid Unreal asset header in `{path}`: {err}"),
        Location::file(path.to_owned()),
    )
    .with_category(RuleCategory::Correctness)
    .with_confidence(Confidence::High)
    .with_hint(Hint::new(
        "Verify the asset was not corrupted by Git LFS/Perforce text-mode mangling or a failed save.",
    ))
}

fn inspect_single_asset(
    rel_path: &Utf8Path,
    header: &Imports,
    redirectors: bool,
    budget: Option<usize>,
    review_editor: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    // rule-source: unreal/uasset-object-redirector header
    if redirectors && header.has_object_redirector {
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
    if let Some(limit) = budget
        && game_imports.len() > limit
    {
        diagnostics.push(
            Diagnostic::new(
                RULE_UASSET_EXCESSIVE_HARD_REFS,
                LINTER_NAME,
                Severity::Warning,
                format!(
                    "Asset `{rel_path}` has {} hard `/Game/` package references (budget: {})",
                    game_imports.len(),
                    limit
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
    if review_editor {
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

struct Package<'a> {
    path: &'a Utf8Path,
    imports: BTreeSet<String>,
}

// rule-source: unreal/uasset-circular-reference kosaraju
fn detect_uasset_cycles(
    packages: &BTreeMap<String, Package<'_>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut graph = DiGraph::new();
    let nodes: HashMap<_, _> = packages
        .keys()
        .map(|pkg| (pkg, graph.add_node(pkg.as_str())))
        .collect();
    for (src, package) in packages {
        for dep in &package.imports {
            if let Some(&dst) = nodes.get(dep) {
                graph.add_edge(nodes[src], dst, ());
            }
        }
    }

    for scc in kosaraju_scc(&graph)
        .into_iter()
        .filter(|group| group.len() > 1)
    {
        let members: BTreeSet<_> = scc.iter().map(|&node| graph[node]).collect();
        let Some(&first) = members.first() else {
            continue;
        };
        // Search only within this component. A witness need not visit every member.
        let imports = members.iter().flat_map(|&from| {
            packages[from]
                .imports
                .iter()
                .map(String::as_str)
                .filter(|to| members.contains(to))
                .map(move |to| Edge {
                    from,
                    to,
                    kind: cycles::Dependency::HeaderImport,
                    guard: Guard::Always,
                    site: Location::file(packages[from].path),
                })
        });
        let evidence =
            cycles::PackageGraph::new(cycles::View::HeaderImports, Inventory::Complete, imports);
        let sorted: Vec<_> = members.iter().copied().collect();
        // The old message identified the whole component. Keep its baseline key
        // even when the shortest witness changes, never display it as a path.
        let identity = format!(
            "Circular hard-reference cycle between Unreal assets: {}",
            sorted.join(" -> ")
        );
        let mut message = String::from("Package header import cycle");
        let mut show_group = true;
        if let Coverage::Covered(path) = evidence.cycle_through(&first) {
            show_group = path.rest.len() + 1 < sorted.len();
            message.push_str(": ");
            message.push_str(first);
            for edge in std::iter::once(path.first).chain(path.rest) {
                message.push_str(" -> ");
                message.push_str(edge.to);
            }
        }
        if show_group {
            message.push_str("; group members: ");
            message.push_str(&sorted.join(", "));
        }
        let mut diagnostic = Diagnostic::new(
                RULE_UASSET_CIRCULAR_REF,
                LINTER_NAME,
                Severity::Error,
                message,
                Location::file(packages[first].path),
            )
            .with_context_fingerprint(&identity)
            .with_category(RuleCategory::Architecture)
            .with_confidence(Confidence::High)
            .with_hint(Hint::new(
                "Check the dependency types in the Asset Registry for the intended target. Header imports alone do not establish a hard load cycle or a cook failure.",
            ));
        // A shorter witness can omit members that still affect this finding.
        for member in sorted.iter().skip(1) {
            diagnostic = diagnostic.with_related(
                Location::file(packages[*member].path),
                "Member of this package import cycle group",
            );
        }
        diagnostics.push(diagnostic);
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
mod tests;
