use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

/// Read-only filesystem metadata captured for a file during discovery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMetadata {
    pub size: u64,
    pub is_symlink: bool,
    pub symlink_target: Option<Utf8PathBuf>,
    pub is_readonly: bool,
    pub is_executable: bool,
    pub modified_unix_secs: Option<u64>,
}

impl FileMetadata {
    /// Reads filesystem metadata (without following symlinks) for `path`.
    pub fn from_path(path: &Utf8Path) -> Result<Self> {
        let meta = fs::symlink_metadata(path)
            .with_context(|| format!("failed to read metadata for `{path}`"))?;
        let is_symlink = meta.file_type().is_symlink();
        let symlink_target = if is_symlink {
            fs::read_link(path)
                .ok()
                .and_then(|p| Utf8PathBuf::from_path_buf(p).ok())
        } else {
            None
        };
        let modified_unix_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());

        #[cfg(unix)]
        let is_executable = {
            use std::os::unix::fs::PermissionsExt;
            (meta.permissions().mode() & 0o111) != 0
        };
        #[cfg(not(unix))]
        let is_executable = false;

        Ok(Self {
            size: meta.len(),
            is_symlink,
            symlink_target,
            is_readonly: meta.permissions().readonly(),
            is_executable,
            modified_unix_secs,
        })
    }
}

/// Read-only filesystem view injected into workspace-level rules so they can inspect
/// sibling files, symlink targets, and metadata without touching `std::fs` directly.
pub trait ReadOnlyFs: Send + Sync {
    /// True only when this snapshot already rules out NUL-free UTF-8 for the
    /// given path. False means unknown; byte reads remain independent.
    fn graph_text_unavailable(&self, _rel_path: &Utf8Path) -> bool {
        false
    }

    fn exists(&self, rel_path: &Utf8Path) -> bool;
    fn metadata(&self, rel_path: &Utf8Path) -> Result<FileMetadata>;
    fn read_bytes(&self, rel_path: &Utf8Path) -> Result<Vec<u8>>;
    /// Reads at most `max_bytes` from the start of a file (used for bounded header-only binary inspection).
    fn read_prefix(&self, rel_path: &Utf8Path, max_bytes: usize) -> Result<Vec<u8>> {
        let mut bytes = self.read_bytes(rel_path)?;
        bytes.truncate(max_bytes);
        Ok(bytes)
    }
    fn read_dir(&self, rel_dir: &Utf8Path) -> Result<Vec<Utf8PathBuf>>;
}

/// Production `ReadOnlyFs` backed by the OS filesystem, scoped to a workspace root.
#[derive(Debug, Clone)]
pub struct OsReadOnlyFs {
    root: Utf8PathBuf,
}

impl OsReadOnlyFs {
    pub fn new(root: Utf8PathBuf) -> Self {
        Self { root }
    }

    fn resolve(&self, rel_path: &Utf8Path) -> Utf8PathBuf {
        if rel_path.is_absolute() {
            rel_path.to_path_buf()
        } else {
            self.root.join(rel_path)
        }
    }
}

impl ReadOnlyFs for OsReadOnlyFs {
    fn exists(&self, rel_path: &Utf8Path) -> bool {
        self.resolve(rel_path).exists()
    }

    fn metadata(&self, rel_path: &Utf8Path) -> Result<FileMetadata> {
        FileMetadata::from_path(&self.resolve(rel_path))
    }

    fn read_bytes(&self, rel_path: &Utf8Path) -> Result<Vec<u8>> {
        let abs = self.resolve(rel_path);
        fs::read(&abs).with_context(|| format!("failed to read `{abs}`"))
    }

    fn read_prefix(&self, rel_path: &Utf8Path, max_bytes: usize) -> Result<Vec<u8>> {
        let abs = self.resolve(rel_path);
        let file = File::open(&abs).with_context(|| format!("failed to open `{abs}`"))?;
        let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
        file.take(max_bytes as u64)
            .read_to_end(&mut buf)
            .with_context(|| format!("failed to read prefix of `{abs}`"))?;
        Ok(buf)
    }

    fn read_dir(&self, rel_dir: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
        let abs = self.resolve(rel_dir);
        let mut entries = Vec::new();
        for entry in fs::read_dir(&abs).with_context(|| format!("failed to read dir `{abs}`"))? {
            let entry = entry?;
            if let Ok(p) = Utf8PathBuf::from_path_buf(entry.path()) {
                let rel = p
                    .strip_prefix(&self.root)
                    .map_or_else(|_| p.clone(), Utf8Path::to_path_buf);
                entries.push(rel);
            }
        }
        entries.sort();
        Ok(entries)
    }
}

/// Pure in-memory `ReadOnlyFs` for deterministic unit and property tests.
#[derive(Debug, Default, Clone)]
pub struct MemoryReadOnlyFs {
    files: BTreeMap<String, (Vec<u8>, FileMetadata)>,
}

impl MemoryReadOnlyFs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, rel_path: impl Into<String>, bytes: Vec<u8>, meta: FileMetadata) {
        let key = rel_path.into().replace('\\', "/");
        self.files.insert(key, (bytes, meta));
    }

    fn normalize(rel_path: &Utf8Path) -> String {
        rel_path
            .as_str()
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_string()
    }
}

impl ReadOnlyFs for MemoryReadOnlyFs {
    fn exists(&self, rel_path: &Utf8Path) -> bool {
        self.files.contains_key(&Self::normalize(rel_path))
    }

    fn metadata(&self, rel_path: &Utf8Path) -> Result<FileMetadata> {
        let key = Self::normalize(rel_path);
        self.files
            .get(&key)
            .map(|(_, m)| m.clone())
            .ok_or_else(|| anyhow::anyhow!("file not found in MemoryReadOnlyFs: `{key}`"))
    }

    fn read_bytes(&self, rel_path: &Utf8Path) -> Result<Vec<u8>> {
        let key = Self::normalize(rel_path);
        self.files
            .get(&key)
            .map(|(b, _)| b.clone())
            .ok_or_else(|| anyhow::anyhow!("file not found in MemoryReadOnlyFs: `{key}`"))
    }

    fn read_prefix(&self, rel_path: &Utf8Path, max_bytes: usize) -> Result<Vec<u8>> {
        let key = Self::normalize(rel_path);
        self.files
            .get(&key)
            .map(|(b, _)| b[..b.len().min(max_bytes)].to_vec())
            .ok_or_else(|| anyhow::anyhow!("file not found in MemoryReadOnlyFs: `{key}`"))
    }

    fn read_dir(&self, rel_dir: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
        let prefix = Self::normalize(rel_dir);
        let mut out = Vec::new();
        for key in self.files.keys() {
            if prefix.is_empty() || prefix == "." || key.starts_with(&format!("{prefix}/")) {
                out.push(Utf8PathBuf::from(key));
            }
        }
        if out.is_empty() && !prefix.is_empty() && prefix != "." {
            bail!("directory not found in MemoryReadOnlyFs: `{prefix}`");
        }
        Ok(out)
    }
}

/// A working-tree selection. Links are individual entries, never walk roots.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum WorkingTarget {
    Entry(Utf8PathBuf),
    Walk(Utf8PathBuf),
}

impl WorkingTarget {
    fn inspect(path: &Utf8Path) -> Result<Self> {
        let meta = fs::symlink_metadata(path).with_context(|| format!("cannot inspect {path}"))?;
        Ok(Self::classify(path.to_owned(), &meta))
    }

    fn classify(path: Utf8PathBuf, meta: &fs::Metadata) -> Self {
        if meta.is_file() || meta.is_symlink() {
            Self::Entry(path)
        } else {
            Self::Walk(path)
        }
    }
}

/// Resolve explicit working-tree selections before filtering, deduplication or writes.
/// VCS snapshots already carry their own entry names; never consult disk for those.
pub fn working_targets(root: &Utf8Path, paths: &[Utf8PathBuf]) -> Result<BTreeSet<WorkingTarget>> {
    if paths.is_empty() {
        return Ok(BTreeSet::from([WorkingTarget::inspect(root)?]));
    }
    let stored_root = root.canonicalize_utf8()?;
    paths
        .iter()
        .map(|path| {
            let target = root.join(path);
            working_target(root, &stored_root, &target)
                .with_context(|| format!("cannot inspect {target}"))
        })
        .collect()
}

fn working_target(
    root: &Utf8Path,
    stored_root: &Utf8Path,
    target: &Utf8Path,
) -> Result<WorkingTarget> {
    if target == root {
        return WorkingTarget::inspect(root);
    }
    // Check each component before resolving `..`. Never turn a path through a
    // directory link into an apparently ordinary file eligible for replacement.
    let parents: Vec<_> = target
        .ancestors()
        .skip(1)
        .take_while(|p| *p != root && !p.as_str().is_empty())
        .collect();
    for parent in parents.into_iter().rev() {
        let meta = fs::symlink_metadata(parent)?;
        if !meta.is_dir() || redirected(&meta) {
            bail!("expected a real directory at {parent}");
        }
    }
    // A trailing slash must not follow a directory link or turn a file
    // supplied as a directory into an edit request.
    let entry = target.components().as_path();
    let meta = fs::symlink_metadata(entry)?;
    if entry.as_str() != target.as_str() && !meta.is_dir() {
        bail!("expected a directory at {target}");
    }
    let target = entry;
    let stored = if meta.is_symlink() {
        // Preserve even a dangling link as a link for the engine's source policy.
        let parent = target.parent().context("link has no parent")?;
        parent
            .canonicalize_utf8()?
            .join(target.file_name().context("link has no name")?)
    } else {
        if redirected(&meta) {
            bail!("redirected working path: {target}");
        }
        target.canonicalize_utf8()?
    };
    // Recover actual case without folding distinct path names. Keep the caller's
    // root form (not a Windows verbatim prefix) and support external targets.
    let path = match stored.strip_prefix(stored_root) {
        Ok(relative) => root.join(relative),
        Err(_) => target.to_owned(),
    };
    Ok(WorkingTarget::classify(path, &meta))
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes junctions, not just symlinks.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

/// Compiled include/exclude glob matcher normalizing Windows backslashes to `/`.
#[derive(Debug, Default, Clone)]
pub struct PathFilter {
    include: Option<GlobSet>,
    exclude: Option<GlobSet>,
}

impl PathFilter {
    pub fn compile(include_patterns: &[String], exclude_patterns: &[String]) -> Result<Self> {
        Ok(Self {
            include: build_globset(include_patterns)?,
            exclude: build_globset(exclude_patterns)?,
        })
    }

    pub fn matches(&self, rel_path: &Utf8Path) -> bool {
        let normalized = rel_path.as_str().replace('\\', "/");
        if let Some(ex) = &self.exclude
            && ex.is_match(&normalized)
        {
            return false;
        }
        if let Some(inc) = &self.include
            && !inc.is_match(&normalized)
        {
            return false;
        }
        true
    }
}

fn build_globset(patterns: &[String]) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        builder.add(Glob::new(pat)?);
    }
    Ok(Some(builder.build()?))
}

/// Append matching files in sorted order without reordering previous layers.
pub fn collect_files_recursive<F>(dir: &Path, predicate: &F, out: &mut Vec<PathBuf>) -> Result<()>
where
    F: Fn(&Path) -> bool,
{
    let start = out.len();
    collect_matching(dir, predicate, out)?;
    out[start..].sort();
    Ok(())
}

fn collect_matching(
    dir: &Path,
    predicate: &impl Fn(&Path) -> bool,
    out: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_matching(&path, predicate, out)?;
        } else if predicate(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// Markdown suffixes supported by the file and source checks, without the dot.
pub fn is_markdown_extension(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
}

/// Candidate C++ sources and headers, including ambiguous .h files.
/// Callers still decide language and project applicability from content.
pub fn is_cpp_extension(ext: &str) -> bool {
    ["h", "hpp", "hh", "hxx", "cpp", "cc", "cxx"]
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}
