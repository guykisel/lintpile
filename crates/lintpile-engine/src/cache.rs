use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::package::PackageImports;
use lintpile_core::{Diagnostic, FileMetadata, Linter, LintpileConfig, WorkspaceFileSummary};
use serde::{Deserialize, Serialize};
use tracing::debug;

fn executable_digest(path: &Path) -> io::Result<blake3::Hash> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(fs::File::open(path)?)?;
    Ok(hasher.finalize())
}

fn running_executable() -> io::Result<blake3::Hash> {
    // Follow the running image, not a newer installation at its former path.
    #[cfg(target_os = "linux")]
    let path = Path::new("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let path = &env::current_exe()?;
    executable_digest(path)
}

// A process may run multiple checks. Never re-read a replacement between them.
static IMAGE: OnceLock<io::Result<blake3::Hash>> = OnceLock::new();

/// Overlap the first cache-enabled CLI check's image read with loading linters.
/// Only the read uses a Rayon worker. The caller retains its thread and errors.
pub fn with_executable_prefetch<T>(load: impl FnOnce() -> T) -> T {
    if IMAGE.get().is_some() {
        return load();
    }
    rayon::in_place_scope(|scope| {
        scope.spawn(|_| {
            let _span = tracing::info_span!("lintpile::executable_prefetch").entered();
            IMAGE.get_or_init(running_executable);
        });
        load()
    })
}

/// Without an executable identity, callers must bypass both cache reads and writes.
pub fn analysis_key(config: &LintpileConfig, linters: &[Box<dyn Linter>]) -> Option<String> {
    key_for_image(config, linters, IMAGE.get_or_init(running_executable))
}

fn key_for_image(
    config: &LintpileConfig,
    linters: &[Box<dyn Linter>],
    image: &io::Result<blake3::Hash>,
) -> Option<String> {
    let digest = image.as_ref().ok()?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(config.cache_fingerprint().as_bytes());
    for linter in linters {
        for input in [linter.name(), linter.cache_key()] {
            hasher.update(blake3::hash(input.as_bytes()).as_bytes());
        }
    }
    hasher.update(digest.as_bytes());
    Some(hasher.finalize().to_hex().to_string())
}

#[derive(Default)]
struct Projections {
    script_calls: Option<String>,
    package_imports: Option<String>,
}

pub(super) struct AnalysisCache {
    pub loaded: DiskCache,
    projections: Projections,
    pub next: Mutex<DiskCache>,
}

impl AnalysisCache {
    pub fn open(path: &Utf8Path, key: String, scoped: bool) -> Self {
        let (loaded, projections) = DiskCache::read(path, &key);
        // Scoped checks must retain entries for files not in the selection.
        let next = if scoped {
            loaded.clone()
        } else {
            DiskCache::empty(key)
        };
        Self {
            loaded,
            projections,
            next: Mutex::new(next),
        }
    }
}

const CACHE_SCHEMA_VERSION: u32 = 3;

/// Preserve the original text classification without decoding cache hits again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextState {
    Available,
    /// File rules can consume this text, but workspace text readers reject it.
    Utf8WithNul,
    OverLimit,
    Binary,
    InvalidUtf8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFileEntry {
    pub content_hash: String,
    pub text_state: TextState,
    pub size: usize,
    pub diagnostics: Vec<Diagnostic>,
    pub suppressed_count: usize,
    // Additive v3 data: keep the aggregate for readers that only need totals.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub suppressed_by_rule: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskCache {
    pub version: u32,
    pub tool_version: String,
    pub config_hash: String,
    pub entries: BTreeMap<String, CachedFileEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    script_calls: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package_imports: Option<String>,
}

// Only an absent entry or a writable regular file is ours to replace.
fn can_publish(entry: io::Result<fs::Metadata>) -> bool {
    match entry {
        Ok(meta) => meta.is_file() && !meta.permissions().readonly(),
        Err(err) => err.kind() == io::ErrorKind::NotFound,
    }
}

impl DiskCache {
    pub fn empty(config_hash: String) -> Self {
        Self {
            version: CACHE_SCHEMA_VERSION,
            tool_version: env!("CARGO_PKG_VERSION").to_string(),
            config_hash,
            entries: BTreeMap::new(),
            script_calls: None,
            package_imports: None,
        }
    }

    pub fn cache_file_path(root: &Utf8Path, custom_dir: Option<&Utf8Path>) -> Utf8PathBuf {
        let base_dir = custom_dir.map_or_else(default_cache_dir, |dir| root.join(dir));
        let root_hash = blake3::hash(root.as_str().replace('\\', "/").as_bytes()).to_hex();
        base_dir.join(format!("lintpile-cache-{}.json", &root_hash[..16]))
    }

    pub fn load(path: &Utf8Path, expected_config_hash: &str) -> Self {
        Self::read(path, expected_config_hash).0
    }

    fn read(path: &Utf8Path, expected_config_hash: &str) -> (Self, Projections) {
        let empty = || Self::empty(expected_config_hash.to_string());
        let Ok(raw) = fs::read_to_string(path) else {
            return (empty(), Projections::default());
        };
        let Ok(mut cache) = serde_json::from_str::<Self>(&raw) else {
            return (empty(), Projections::default());
        };
        if cache.version != CACHE_SCHEMA_VERSION || cache.tool_version != env!("CARGO_PKG_VERSION")
        {
            return (empty(), Projections::default());
        }
        // Projection keys cover extractor inputs independently of rule policy.
        let projections = Projections {
            package_imports: cache.package_imports.take(),
            script_calls: cache.script_calls.take(),
        };
        if cache.config_hash != expected_config_hash {
            return (empty(), projections);
        }
        debug!(path=%path,entries=cache.entries.len(),"loaded incremental disk cache");
        (cache, projections)
    }

    pub(super) fn publish(
        mut self,
        path: &Utf8Path,
        root: &Utf8Path,
        config: &LintpileConfig,
        calls: &lintpile_core::script::ScriptCalls,
        packages: Option<PackageImports>,
    ) {
        if config.workspace.cache_script_calls {
            self.script_calls = encode(root, SCRIPT, &calls.snapshot());
        }
        if let Some(packages) = packages {
            self.package_imports = encode(root, PACKAGE, &packages.take_current());
        }
        self.save(path);
    }

    pub fn save(&self, path: &Utf8Path) {
        if let Some(parent) = path.parent()
            && !parent.as_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        // Never truncate another name for the same file. Keep cache failures
        // non-fatal and do not replace a read-only file or a link to one.
        if !can_publish(fs::symlink_metadata(path)) {
            return;
        }
        if let Ok(json) = serde_json::to_vec(self)
            && let Ok(tmp) = crate::stage_replacement(path, &json)
        {
            let _ = tmp.persist(path);
        }
    }

    /// Computes a fast `blake3` key incorporating file bytes plus metadata fields that affect rules.
    pub fn file_fingerprint(bytes: &[u8], meta: &FileMetadata) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(bytes);
        hasher.update(&meta.size.to_le_bytes());
        hasher.update(&[u8::from(meta.is_symlink), u8::from(meta.is_executable)]);
        if let Some(target) = &meta.symlink_target {
            hasher.update(target.as_str().as_bytes());
        }
        hasher.finalize().to_hex()[..16].to_string()
    }

    pub fn get(&self, rel_path: &Utf8Path, content_hash: &str) -> Option<&CachedFileEntry> {
        let key = rel_path.as_str().replace('\\', "/");
        self.entries
            .get(&key)
            .filter(|entry| entry.content_hash == content_hash)
            // An older aggregate-only hit cannot tell which grants were used.
            .filter(|entry| {
                entry
                    .suppressed_by_rule
                    .values()
                    .copied()
                    .try_fold(0usize, usize::checked_add)
                    == Some(entry.suppressed_count)
            })
    }

    pub fn insert(
        &mut self,
        rel_path: &Utf8Path,
        content_hash: String,
        summary: &WorkspaceFileSummary,
        text_state: TextState,
        diagnostics: Vec<Diagnostic>,
        suppressed_by_rule: BTreeMap<String, usize>,
    ) {
        let key = rel_path.as_str().replace('\\', "/");
        self.entries.insert(
            key,
            CachedFileEntry {
                content_hash,
                text_state,
                size: summary.size,
                diagnostics,
                suppressed_count: suppressed_by_rule.values().sum(),
                suppressed_by_rule,
            },
        );
    }
}

// Same trusted local cache, publication, preflight and exclusions as diagnostics.
// Bind the payload to root and executable even when rule settings changed.
// The digest detects accidental corruption; it is not authentication.
const SCRIPT: &str = "lintpile.script-cache.v1";
const PACKAGE: &str = "lintpile.package-cache.v1";
const MAX_PROJECTION_BYTES: usize = 2 * 1024 * 1024;

fn encode<T: Serialize>(
    root: &Utf8Path,
    domain: &str,
    entries: &BTreeMap<String, T>,
) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let json = serde_json::to_string(entries).ok()?;
    if json.len() > MAX_PROJECTION_BYTES {
        return None;
    }
    let digest = projection_digest(root, domain, &json)?;
    Some(format!("{digest}{json}"))
}

fn decode<T: serde::de::DeserializeOwned>(
    root: &Utf8Path,
    domain: &str,
    blob: Option<&str>,
) -> Option<T> {
    let (digest, json) = blob?.split_at_checked(64)?;
    if json.len() > MAX_PROJECTION_BYTES
        || projection_digest(root, domain, json)?.to_hex().as_str() != digest
    {
        return None;
    }
    serde_json::from_str(json).ok()
}

fn projection_digest(root: &Utf8Path, domain: &str, json: &str) -> Option<blake3::Hash> {
    let image = IMAGE.get()?.as_ref().ok()?;
    let mut hash = blake3::Hasher::new_derive_key(domain);
    Some(
        hash.update(image.as_bytes())
            .update(root.as_str().as_bytes())
            .update(&[0])
            .update(json.as_bytes())
            .finalize(),
    )
}

impl AnalysisCache {
    pub fn packages(&self, root: &Utf8Path) -> PackageImports {
        decode(root, PACKAGE, self.projections.package_imports.as_deref())
            .map_or_default(PackageImports::restore)
    }

    pub fn finish_files(
        self,
        root: &Utf8Path,
        config: &LintpileConfig,
        calls: &lintpile_core::script::ScriptCalls,
    ) -> Option<DiskCache> {
        if config.workspace.cache_script_calls
            && let Some(entries) = decode(root, SCRIPT, self.projections.script_calls.as_deref())
        {
            calls.restore(entries);
        }
        self.next.into_inner().ok()
    }
}

fn default_cache_dir() -> Utf8PathBuf {
    let base = env::var("USERPROFILE")
        .or_else(|_| env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    Utf8PathBuf::from(base).join(".lintpile-cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_engine_rechecks_writers_and_rejects_another_root() -> anyhow::Result<()> {
        use lintpile_core::config::StateKeysConfig;
        use lintpile_smells::StateKeysLinter;
        use lintpile_vcs::FsProvider;
        let dir = tempfile::tempdir()?;
        let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
        let vcs = FsProvider::new(root.clone());
        let mut cfg = LintpileConfig::default();
        cfg.workspace.cache_dir = Some(".cache".into());
        cfg.workspace.cache_script_calls = true;
        cfg.linters.state_keys.insert(
            "game".into(),
            StateKeysConfig {
                readers: vec!["read".into()],
                writers: vec!["write".into()],
                sources: vec!["game.py".into()],
                external_keys: vec![],
            },
        );
        let engine = crate::Engine::new(vec![Box::new(StateKeysLinter::new(&cfg)?)]);
        let opts = crate::RunOptions::default();
        let path = root.join("game.py");
        fs::write(&path, "read('jump_heavy')\nwrite('jump_heavy')\n")?;
        assert_eq!(engine.run(&root, &cfg, &vcs, &opts)?.diagnostics.len(), 0);
        let cache = DiskCache::cache_file_path(&root, cfg.workspace.cache_dir.as_deref());
        let source = "read('jump_heavy')\nwrite('jump_heavy')\n";
        for (project, reuse) in [(&root, true), (&root.join("other"), false)] {
            let calls = lintpile_core::script::ScriptCalls::default();
            let loaded = AnalysisCache::open(&cache, "new-policy".into(), false);
            assert!(loaded.finish_files(project, &cfg, &calls).is_some());
            assert_eq!(
                calls.python(source, &["read", "write"], || None).is_some(),
                reuse
            );
        }
        fs::write(path, "read('jump_heavy')\nwrite('jump_haevy')\n")?;
        assert_eq!(engine.run(&root, &cfg, &vcs, &opts)?.diagnostics.len(), 1);
        Ok(())
    }

    #[test]
    fn prefetch_joins_before_return_and_preserves_loader_errors() {
        let mut calls = 0;
        let thread = std::thread::current().id();
        for expected in 1..=2 {
            let result: Result<(), _> = with_executable_prefetch(|| {
                assert_eq!(thread, std::thread::current().id());
                calls += 1;
                Err("invalid rule")
            });
            assert_eq!(calls, expected);
            assert_eq!(result, Err("invalid rule"));
            assert!(IMAGE.get().is_some());
        }
    }

    #[test]
    fn cache_refresh_preserves_hard_linked_snapshots_and_unrecognized_data() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let path = root.join("cache/entries.json");
        let old = DiskCache::empty("old".into());
        old.save(&path);
        for (i, bytes) in [
            serde_json::to_vec(&old).unwrap(),
            br#"{"line":"Ready"}"#.to_vec(),
        ]
        .into_iter()
        .enumerate()
        {
            fs::write(&path, &bytes).unwrap();
            let snapshot = root.join(format!("snapshot-{i}"));
            fs::hard_link(&path, &snapshot).unwrap();
            let next = DiskCache::empty("new".into());
            next.save(&path);
            assert_eq!(fs::read(&snapshot).unwrap(), bytes);
            assert_eq!(fs::read(&path).unwrap(), serde_json::to_vec(&next).unwrap());
        }
    }

    #[test]
    fn failed_metadata_lookup_is_not_evidence_of_absence() {
        assert!(!can_publish(Err(io::ErrorKind::PermissionDenied.into())));
        assert!(can_publish(Err(io::ErrorKind::NotFound.into())));
    }

    #[test]
    fn cache_save_respects_read_only_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let path = Utf8Path::from_path(dir.path())
            .unwrap()
            .join("entries.json");
        fs::write(&path, b"original").unwrap();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked).unwrap();
        DiskCache::empty("new".into()).save(&path);
        fs::set_permissions(&path, original).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"original");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn cache_save_preserves_symbolic_link_and_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let target = root.join("dialogue.json");
        let path = root.join("entries.json");
        fs::write(&target, b"original").unwrap();
        if !crate::tests::create_file_link(target.as_std_path(), path.as_std_path()) {
            return;
        }
        DiskCache::empty("new".into()).save(&path);
        assert!(path.is_symlink());
        assert_eq!(fs::read(target).unwrap(), b"original");
    }

    #[cfg(windows)]
    #[test]
    fn failed_cache_replacement_preserves_bytes_and_removes_temporary_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = Utf8Path::from_path(dir.path())
            .unwrap()
            .join("entries.json");
        fs::write(&path, b"original").unwrap();
        // Allow reads and writes but deny deletion, so only publication fails.
        let _reader = fs::File::options()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        DiskCache::empty("new".into()).save(&path);
        assert_eq!(fs::read(path).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn executable_identity_tracks_bytes_even_when_metadata_matches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tool");
        let config = LintpileConfig::default();
        let key = || key_for_image(&config, &[], &executable_digest(&path));
        assert_eq!(key(), None);
        let mut bytes = vec![0; 128 * 1024];
        fs::write(&path, &bytes).unwrap();
        let stamp = path.metadata().unwrap().modified().unwrap();
        let first = key().unwrap();
        assert_eq!(Some(&first), key().as_ref());

        *bytes.last_mut().unwrap() = 1;
        fs::write(&path, &bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert_eq!(stamp, path.metadata().unwrap().modified().unwrap());
        assert_ne!(first, key().unwrap());
    }
}
