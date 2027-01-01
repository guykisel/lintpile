use super::*;
use lintpile_core::{OsReadOnlyFs, RuleMetadata};
use std::sync::atomic::AtomicUsize;

struct Probe {
    fs: OsReadOnlyFs,
    reads: AtomicUsize,
}

impl ReadOnlyFs for Probe {
    fn exists(&self, _: &Utf8Path) -> bool {
        unreachable!()
    }
    fn metadata(&self, _: &Utf8Path) -> Result<FileMetadata> {
        unreachable!()
    }
    fn read_dir(&self, _: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
        unreachable!()
    }
    fn read_bytes(&self, _: &Utf8Path) -> Result<Vec<u8>> {
        panic!("unbounded read")
    }
    fn read_prefix(&self, path: &Utf8Path, limit: usize) -> Result<Vec<u8>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.fs.read_prefix(path, limit)
    }
}

struct FileConsumer(FileInput);

impl Linter for FileConsumer {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        vec![]
    }
    fn check_file(&self, ctx: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        // A late NUL is valid file-local UTF-8, even with no graph text.
        assert!(!ctx.is_binary);
        assert_eq!(ctx.text(), std::str::from_utf8(&ctx.bytes).ok());
        if ctx.bytes.ends_with(&[0]) {
            assert_eq!(ctx.line_col(4096).unwrap().column, 4097);
        }
        vec![]
    }
    fn check_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        for file in &ctx.files {
            let bytes = ctx.read_source_bytes(file, cfg).unwrap();
            let expected = std::str::from_utf8(&bytes)
                .ok()
                .filter(|s| !s.contains('\0'));
            assert_eq!(
                ctx.fs.graph_text_unavailable(&file.rel_path),
                expected.is_none()
            );
            assert_eq!(ctx.read_text(file, cfg).as_deref(), expected);
            assert!(!file.is_binary);
        }
        vec![]
    }
    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        matches!(path.as_str(), "selected" | "companion" | "tool.toml")
    }
    fn file_input(&self, _: &Utf8Path, _: &LintpileConfig) -> FileInput {
        self.0
    }
}

#[test]
fn unavailable_graph_text_does_not_reopen_or_block_bytes() -> Result<()> {
    use FileInput::{Bytes, Text};
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let path = root.join("tool.toml");
    let probe = Arc::new(Probe {
        fs: OsReadOnlyFs::new(root.clone()),
        reads: AtomicUsize::new(0),
    });
    let ctx = WorkspaceContext {
        script_calls: lintpile_core::script::ScriptCalls::default(),
        root,
        files: vec![],
        fs: probe.clone(),
    };
    let inputs = Companions {
        selected: BTreeSet::new(),
        paths: vec![(path.clone(), "tool.toml".into())],
        scope: GraphScope::Paths,
    };
    let cfg = LintpileConfig::default();
    for order in [[Text, Bytes, Text], [Bytes, Text, Text]] {
        for tail in [0xff, 0, b'a'] {
            let mut bytes = vec![b'a'; 4096];
            bytes.push(tail);
            std::fs::write(&path, &bytes)?;
            let mut evidence = WorkspaceEvidence::default();
            probe.reads.store(0, Ordering::Relaxed);
            for required in order {
                let _ = scoped_graph_checks(
                    &ctx,
                    &cfg,
                    &FileConsumer(required),
                    |_| {},
                    |graph| {
                        let file = &graph.files[0];
                        assert!(!file.is_binary);
                        if required == Bytes {
                            assert_eq!(graph.read_source_bytes(file, &cfg).unwrap(), bytes);
                        } else {
                            let text = graph.read_text(file, &cfg);
                            assert_eq!(
                                text.as_deref().map(str::as_bytes),
                                (tail == b'a').then_some(bytes.as_slice())
                            );
                        }
                        WorkspaceAnalysis::default()
                    },
                    &inputs,
                    &mut evidence,
                )?;
            }
            // One classification and one byte consumer. Only the repaired
            // snapshot should also read the source for each text consumer.
            assert_eq!(
                probe.reads.load(Ordering::Relaxed),
                if tail == b'a' { 4 } else { 2 }
            );
        }
    }
    Ok(())
}

#[test]
fn selected_evidence_follows_content_on_cache_hits_and_same_size_repairs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let provider = lintpile_vcs::FsProvider::new(root.clone());
    let engine = crate::Engine::new(vec![Box::new(FileConsumer(FileInput::Text))]);
    let cfg = LintpileConfig::default();
    let options = crate::RunOptions {
        paths: vec!["selected".into()],
        ..Default::default()
    };
    std::fs::write(root.join("companion"), [0xff])?;
    let mut bytes = vec![b'a'; 4097];
    for tail in [0xff, 0, b'a'] {
        bytes[4096] = tail;
        std::fs::write(root.join("selected"), &bytes)?;
        for hits in [0, 1] {
            let metrics = engine.run(&root, &cfg, &provider, &options)?.metrics;
            assert_eq!(metrics.cache_hits, hits);
            assert_eq!(metrics.files_skipped_binary, 0);
            assert_eq!(
                metrics.source_coverage.invalid_utf8,
                1 + usize::from(tail == 0xff)
            );
            assert_eq!(metrics.source_coverage.binary, usize::from(tail == 0));
        }
    }
    Ok(())
}
