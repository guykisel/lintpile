//! Synthetic downstream graph rule. A renamed or removed task can break an unchanged caller.
use std::sync::Arc;

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Diagnostic, FileContext, FileInput, Inventory, Linter, LintpileConfig, Location, RuleMetadata,
    Severity, WorkspaceAnalysis, WorkspaceContext,
};
use lintpile_engine::{Engine, RunOptions};
use lintpile_vcs::{ChangeScope, FsProvider, Manifest, Submission};

struct TaskReferences;

impl Linter for TaskReferences {
    fn name(&self) -> &'static str {
        "tasks"
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        vec![]
    }
    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        vec![]
    }
    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        matches!(path.extension(), Some("cs" | "xml"))
    }
    fn check_workspace(&self, ctx: &WorkspaceContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        let task = Utf8Path::new("Task.cs");
        let caller = Utf8Path::new("Build.xml");
        if !ctx.files.iter().any(|f| f.rel_path == caller)
            || !ctx.fs.read_bytes(caller).is_ok_and(|b| b == b"<Build/>")
            || ctx
                .fs
                .read_bytes(task)
                .is_ok_and(|b| b == b"class Build {}")
        {
            return vec![];
        }
        vec![Diagnostic::new(
            "tasks/missing",
            self.name(),
            Severity::Error,
            "missing Build task",
            Location::file(caller),
        )
        .with_related(Location::file(task), "task definition")]
    }
}

#[test]
fn proposed_changes_recheck_unchanged_callers_without_reading_the_checkout() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let engine = Engine::new(vec![Box::new(TaskReferences)]);
    let provider = FsProvider::new(root.clone());
    let base = Manifest::from([
        ("Build.xml".into(), b"<Build/>".to_vec()),
        ("Task.cs".into(), b"class Build {}".to_vec()),
    ]);
    for replacement in [None, Some("class Other {}"), Some("class Build {}")] {
        let mut proposed = base.clone();
        proposed.remove(Utf8Path::new("Task.cs"));
        if let Some(value) = replacement {
            proposed.insert("Task.cs".into(), value.as_bytes().to_vec());
        }
        let input = Submission::from_manifests(&root, base.clone(), proposed)?;
        let options = RunOptions {
            change_scope: Some(ChangeScope::Staged),
            submission: Some(Arc::new(input)),
            ..RunOptions::default()
        };
        let result = engine.run(&root, &LintpileConfig::default(), &provider, &options)?;
        let paths: Vec<_> = result
            .diagnostics
            .iter()
            .map(|d| d.location.path.as_str())
            .collect();
        if replacement == Some("class Build {}") {
            assert_eq!(paths, Vec::<&str>::new());
        } else {
            assert_eq!(paths, ["Build.xml"]);
        }
    }
    assert_eq!(std::fs::read_dir(root)?.count(), 0);
    Ok(())
}

#[test]
fn byte_requirements_do_not_certify_a_skipped_read_or_require_utf8() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let provider = FsProvider::new(root.clone());
    let mut cfg = LintpileConfig::default();
    cfg.workspace.max_text_read_bytes = 4;
    cfg.linters.files.max_file_size_bytes = Some(4);
    let path = Utf8PathBuf::from("Content/Localization/Game/Game.archive");
    let options = RunOptions {
        paths: vec![path.clone()],
        record_provenance: true,
        ..Default::default()
    };
    let engine = Engine::new(vec![Box::new(lintpile_files::FilesLinter)]);
    std::fs::create_dir_all(root.join("Content/Localization/Game"))?;
    std::fs::write(root.join(&path), [0xff, 0xfe, b'{', 0, b'}', 0])?;
    for hits in [0, 1] {
        let result = engine.run(&root, &cfg, &provider, &options)?;
        assert_eq!(result.metrics.cache_hits, hits);
        assert_eq!(result.metrics.source_coverage.over_limit, 1);
        assert!(result.recorded_baseline().is_none());
        assert_eq!(result.diagnostics[0].rule_id, "files/max-file-size");
    }
    std::fs::write(root.join(path), [0xff, 0xfe, b'{', 0])?;
    let mut result = engine.run(&root, &cfg, &provider, &options)?;
    assert_eq!(result.diagnostics.len(), 2);
    assert!(!result.metrics.source_coverage.incomplete());
    let expected = lintpile_core::Baseline::from_diagnostics(&result.diagnostics);
    let mut other = engine.run(
        &root,
        &cfg,
        &provider,
        &RunOptions {
            paths: options.paths.clone(),
            ..Default::default()
        },
    )?;
    other.diagnostics.clear();
    std::mem::swap(&mut result.diagnostics, &mut other.diagnostics);
    assert!(other.recorded_baseline().is_none());
    let recorded = result.recorded_baseline().expect("complete scoped scan");
    assert_eq!(recorded.fingerprints, expected.fingerprints);
    assert!(matches!(
        recorded.provenance.as_ref().unwrap().scope,
        lintpile_core::baseline::ScanScope::Paths
    ));
    Ok(())
}

/// A second graph shares XML inputs with `TaskReferences`. A copied companion
/// must not trigger another graph unless the shared input itself changed.
struct Catalog(FileInput);

impl Linter for Catalog {
    fn name(&self) -> &'static str {
        "catalog"
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        vec![]
    }
    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        vec![]
    }
    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        matches!(path.extension(), Some("xml" | "json"))
    }
    fn file_input(&self, path: &Utf8Path, cfg: &LintpileConfig) -> FileInput {
        if self.needs_workspace_manifest(path, cfg) && path.extension() == Some("xml") {
            self.0
        } else {
            FileInput::Metadata
        }
    }
    fn analyze_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> WorkspaceAnalysis {
        // Only the text consumer needs a complete tag.
        let partial = ctx.files.iter().any(|f| {
            self.file_input(&f.rel_path, cfg) == FileInput::Text
                && ctx.read_text(f, cfg).is_some_and(|s| !s.ends_with('>'))
        });
        WorkspaceAnalysis {
            diagnostics: Vec::new(),
            inventory: if partial {
                Inventory::Partial
            } else {
                Inventory::Complete
            },
            ..WorkspaceAnalysis::default()
        }
    }
    fn needs_workspace_manifest(&self, path: &Utf8Path, cfg: &LintpileConfig) -> bool {
        cfg.targets.contains_key("catalog") && self.is_workspace_manifest(path)
    }
}

#[test]
fn graph_coverage_counts_shared_text_once_and_skips_metadata_only_inputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let provider = FsProvider::new(root.clone());
    let mut cfg = LintpileConfig::default();
    cfg.targets.insert("catalog".into(), "1".into());
    std::fs::write(root.join("selected.xml"), "<Build/>")?;
    std::fs::write(root.join("shared.xml"), [0])?;
    std::fs::write(root.join("metadata.json"), [0])?;
    let options = RunOptions {
        paths: vec!["selected.xml".into()],
        record_provenance: true,
        ..Default::default()
    };
    let bytes = Engine::new(vec![Box::new(Catalog(FileInput::Bytes))]);
    let binary = bytes.run(&root, &cfg, &provider, &options)?;
    assert!(!binary.metrics.source_coverage.incomplete());
    assert!(binary.recorded_baseline().is_some());

    let engine = Engine::new(vec![
        Box::new(Catalog(FileInput::Bytes)),
        Box::new(Catalog(FileInput::Text)),
        Box::new(Catalog(FileInput::Text)),
    ]);
    std::fs::write(root.join("unrelated.txt"), "quiet")?;
    std::fs::create_dir_all(root.join(".git/info"))?;
    std::fs::write(root.join(".git/info/exclude"), "exported.xml\n")?;
    std::fs::write(root.join("exported.xml"), "<Build/>")?;
    std::fs::write(root.join(".ignore"), ".ignore\nunrelated.txt\n")?;
    let mut protected = Vec::new();
    let result = engine.run_with_preflight(&root, &cfg, &provider, &options, |inputs| {
        let lintpile_engine::SelectedInputs::Working(paths) = inputs else {
            anyhow::bail!("expected working inputs");
        };
        protected.extend(
            paths
                .filter(|path| path.starts_with(&root))
                .map(Utf8Path::to_owned),
        );
        Ok(())
    })?;
    protected.sort();
    assert_eq!(
        protected,
        [
            ".git/info/exclude",
            ".ignore",
            "metadata.json",
            "selected.xml",
            "shared.xml"
        ]
        .map(|name| root.join(name))
    );
    assert_eq!(result.metrics.files_scanned, 1);
    assert_eq!(result.metrics.source_coverage.binary, 1);
    // The selected file is readable, but the graph needs shared.xml too.
    assert!(result.recorded_baseline().is_none());

    std::fs::write(root.join("shared.xml"), "<Build/")?;
    let partial = engine.run(&root, &cfg, &provider, &options)?;
    assert_eq!(partial.metrics.source_coverage.partial_inventories, 2);
    assert!(partial.recorded_baseline().is_none());

    std::fs::write(root.join("shared.xml"), "<Build/>")?;
    let restored = engine.run(&root, &cfg, &provider, &options)?;
    assert_eq!(restored.metrics.files_scanned, 1);
    assert!(!restored.metrics.source_coverage.incomplete());
    assert!(restored.recorded_baseline().is_some());
    Ok(())
}

#[test]
fn snapshot_only_copies_companions_of_selected_graphs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let engine = Engine::new(vec![
        Box::new(TaskReferences),
        Box::new(Catalog(FileInput::Text)),
    ]);
    let provider = FsProvider::new(root.clone());
    let base = Manifest::from([
        ("Build.xml".into(), b"<Build/>".to_vec()),
        ("Task.cs".into(), b"class Build {}".to_vec()),
        ("large.json".into(), vec![b' '; 524_416]),
        ("ignored.json".into(), b"{}".to_vec()),
        ("note.txt".into(), vec![0]),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.workspace.exclude = vec!["ignored.json".into()];
    for (changed, catalog, expected) in [
        ("Task.cs", true, vec!["Build.xml"]),
        ("Build.xml", true, vec!["Task.cs", "large.json"]),
        ("Build.xml", false, vec!["Task.cs"]),
        ("large.json", true, vec!["Build.xml"]),
        ("large.json", false, vec![]),
        ("ignored.json", true, vec![]),
    ] {
        cfg.targets.clear();
        if catalog {
            cfg.targets.insert("catalog".into(), "1".into());
        }
        let mut proposed = base.clone();
        proposed.remove(Utf8Path::new(changed));
        proposed.insert("note.txt".into(), vec![1]);
        let input = Submission::from_manifests(&root, base.clone(), proposed)?;
        let result = engine.run(
            &root,
            &cfg,
            &provider,
            &RunOptions {
                change_scope: Some(ChangeScope::Staged),
                submission: Some(Arc::new(input)),
                ..Default::default()
            },
        )?;
        let snapshot = result.snapshot.unwrap();
        assert_eq!(snapshot.paths, ["note.txt"]);
        assert_eq!(std::fs::read(snapshot.root.join("note.txt"))?, [1]);
        for (path, bytes) in &base {
            if path == "note.txt" {
                continue;
            }
            let file = snapshot.root.join(path);
            assert_eq!(
                file.exists(),
                expected.contains(&path.as_str()),
                "deleted {changed}, checking {path}"
            );
            if file.exists() {
                assert_eq!(file.metadata()?.len(), bytes.len() as u64);
            }
        }
    }
    Ok(())
}

#[test]
fn shared_discovery_keeps_graph_inputs_independent() -> Result<()> {
    // All three instances have the same pack name. A shared companion must
    // neither activate the middle graph nor leak other paths between graphs.
    struct Graph(&'static [&'static str]);
    impl Linter for Graph {
        fn name(&self) -> &'static str {
            "graph"
        }
        fn rules(&self) -> Vec<RuleMetadata> {
            vec![]
        }
        fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
            vec![]
        }
        fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
            self.0.contains(&path.as_str())
        }
        fn check_workspace(&self, ctx: &WorkspaceContext, _: &LintpileConfig) -> Vec<Diagnostic> {
            let paths: Vec<_> = ctx.files.iter().map(|f| f.rel_path.as_str()).collect();
            vec![Diagnostic::new(
                "graph/inputs",
                self.name(),
                Severity::Warning,
                paths.join(","),
                Location::file("selected"),
            )]
        }
    }
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    for name in [
        "selected", "left", "right", "shared", "inactive", "ignored", "excluded",
    ] {
        std::fs::write(root.join(name), "content")?;
    }
    std::fs::write(root.join(".ignore"), "ignored\n")?;
    let mut cfg = LintpileConfig::default();
    cfg.workspace.exclude = vec!["excluded".into()];
    let provider = FsProvider::new(root.clone());
    let engine = Engine::new(vec![
        Box::new(Graph(&["selected", "left", "shared", "ignored"])),
        Box::new(Graph(&["shared", "inactive"])),
        Box::new(Graph(&["selected", "right", "shared", "excluded"])),
    ]);
    let result = engine.run(
        &root,
        &cfg,
        &provider,
        &RunOptions {
            paths: vec!["selected".into()],
            no_cache: true,
            ..RunOptions::default()
        },
    )?;
    assert_eq!(result.metrics.files_scanned, 1);
    let mut inputs: Vec<_> = result
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    inputs.sort_unstable();
    assert_eq!(
        inputs,
        ["left,selected,shared", "right,selected,shared", "selected"]
    );
    Ok(())
}

#[test]
fn staged_companions_reach_graphs_even_when_an_ignore_comment_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let provider = FsProvider::new(root.clone());
    let engine = Engine::new(vec![
        Box::new(TaskReferences),
        Box::new(Catalog(FileInput::Text)),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.targets.insert("catalog".into(), "1".into());
    let proposed = Manifest::from([
        (".ignore".into(), b"*.xml\n# new\n".to_vec()),
        ("Build.xml".into(), b"<Build/>".to_vec()),
        ("invalid.xml".into(), vec![0xff]),
    ]);
    // The deletions activate both graphs. Neither companion is a file target.
    for change_comment in [false, true] {
        let mut base = proposed.clone();
        base.insert("Task.cs".into(), b"class Build {}".to_vec());
        base.insert("old.xml".into(), b"<Old/>".to_vec());
        if change_comment {
            base.insert(".ignore".into(), b"*.xml\n# old\n".to_vec());
        }
        let input = Submission::from_manifests(&root, base, proposed.clone())?;
        let options = RunOptions {
            change_scope: Some(ChangeScope::Staged),
            submission: Some(Arc::new(input)),
            ..RunOptions::default()
        };
        let result = engine.run(&root, &cfg, &provider, &options)?;
        let snapshot = result.snapshot.unwrap();
        assert!(snapshot.root.join("Build.xml").is_file());
        assert_eq!(result.metrics.files_scanned, usize::from(change_comment));
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].rule_id, "tasks/missing");
        assert_eq!(result.diagnostics[0].location.path, "Build.xml");
        assert_eq!(result.metrics.source_coverage.invalid_utf8, 1);
    }
    Ok(())
}

#[test]
fn scoped_namespaces_limit_proposed_bytes_before_copying() -> Result<()> {
    use lintpile_core::config::StateKeysConfig;
    use lintpile_smells::StateKeysLinter;
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let project = root.join("game");
    let provider = FsProvider::new(root.clone());
    let mut cfg = LintpileConfig::default();
    cfg.workspace.exclude = vec!["excluded.py".into()];
    for (name, paths) in [
        ("quest", vec!["A.py", "B.py"]),
        ("badge", vec!["B.py", "C.py", "excluded.py"]),
        ("bonus", vec!["B.py", "C.py"]),
    ] {
        cfg.linters.state_keys.insert(
            name.into(),
            StateKeysConfig {
                readers: vec!["read".into()],
                writers: vec!["write".into()],
                sources: paths.into_iter().map(String::from).collect(),
                external_keys: vec![],
            },
        );
    }
    let engine = Engine::new(vec![Box::new(StateKeysLinter::new(&cfg)?)]);
    let base = Manifest::from([
        ("game/A.py".into(), b"pass\n".to_vec()),
        ("game/B.py".into(), b"pass\n".to_vec()),
        ("game/C.py".into(), vec![0x81; 131_072]),
        ("game/excluded.py".into(), b"pass\n".to_vec()),
    ]);
    for (deleted, expected) in [("A.py", vec!["B.py"]), ("B.py", vec!["A.py", "C.py"])] {
        let mut proposed = base.clone();
        proposed.remove(&Utf8PathBuf::from(format!("game/{deleted}")));
        proposed.remove(Utf8Path::new("game/excluded.py"));
        proposed.insert("C.py".into(), vec![1]);
        let input = Submission::from_manifests(&root, base.clone(), proposed)?;
        let options = RunOptions {
            change_scope: Some(ChangeScope::Staged),
            submission: Some(Arc::new(input)),
            ..Default::default()
        };
        let result = engine.run(&project, &cfg, &provider, &options)?;
        assert_eq!(result.metrics.files_scanned, 0);
        let direct = deleted == "B.py";
        assert_eq!(
            result.metrics.source_coverage.invalid_utf8,
            usize::from(direct)
        );
        let view = result.snapshot.unwrap();
        assert_eq!(view.companion_paths().collect::<Vec<_>>(), expected);
        assert_eq!(view.root.join("C.py").exists(), direct);
    }
    Ok(())
}
