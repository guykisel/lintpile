use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{FileMetadata, ReadOnlyFs, WorkspaceContext};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Record bounded reads by path and reject unexpected whole-file reads.
pub struct PrefixReads {
    fs: Arc<dyn ReadOnlyFs>,
    reads: Mutex<BTreeMap<Utf8PathBuf, usize>>,
}

impl ReadOnlyFs for PrefixReads {
    fn graph_text_unavailable(&self, path: &Utf8Path) -> bool {
        self.fs.graph_text_unavailable(path)
    }
    fn exists(&self, path: &Utf8Path) -> bool {
        self.fs.exists(path)
    }
    fn metadata(&self, path: &Utf8Path) -> Result<FileMetadata> {
        self.fs.metadata(path)
    }
    fn read_dir(&self, path: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
        self.fs.read_dir(path)
    }
    #[expect(
        clippy::panic,
        reason = "test probe: callers may silently recover from a read error"
    )]
    fn read_bytes(&self, _: &Utf8Path) -> Result<Vec<u8>> {
        panic!("expected bounded workspace reads")
    }
    fn read_prefix(&self, path: &Utf8Path, limit: usize) -> Result<Vec<u8>> {
        *self
            .reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(path.into())
            .or_default() += 1;
        self.fs.read_prefix(path, limit)
    }
}

impl PrefixReads {
    pub fn record(ctx: &mut WorkspaceContext) -> Arc<Self> {
        let probe = Arc::new(Self {
            fs: ctx.fs.clone(),
            reads: Mutex::default(),
        });
        ctx.fs = probe.clone();
        probe
    }
    pub fn count(&self, path: &str) -> usize {
        self.reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(Utf8Path::new(path))
            .copied()
            .unwrap_or_default()
    }
}
