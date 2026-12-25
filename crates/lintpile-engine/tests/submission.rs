//! Synthetic downstream graph rule. A renamed or removed task can break an unchanged caller.
use std::sync::Arc;

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Diagnostic, FileContext, Linter, LintpileConfig, Location, RuleMetadata, Severity,
    WorkspaceContext,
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
