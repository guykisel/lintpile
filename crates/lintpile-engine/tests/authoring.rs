//! Downstream pack: a file check and two rules over one decoded game inventory.
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Fix, FixSafety, Hint, Linter, LintpileConfig, Location,
    Rule, RuleCategory, RuleMetadata, RuleSeverityOverride, Severity, Span, TextEdit,
    WorkspaceAnalysis, WorkspaceContext,
};
use lintpile_engine::{Engine, RunOptions};
use lintpile_vcs::FsProvider;

struct Studio {
    mode: Rule<FileContext>,
    scenes: [Rule<[String]>; 2],
    reads: Arc<AtomicUsize>,
}

fn scene_rule(id: &str, name: &str) -> RuleMetadata {
    let mut metadata = RuleMetadata::new("studio", id, name, name, Severity::Warning);
    metadata.requires.insert("unity".into(), ">=2022.1".into());
    metadata
}

fn mode_fix() -> Fix {
    Fix {
        message: "Use release mode".into(),
        safety: FixSafety::Unsafe,
        edits: vec![TextEdit {
            span: Span::new(0, 5),
            replacement: "release".into(),
        }],
    }
}

fn studio(reads: Arc<AtomicUsize>) -> Studio {
    let mut mode = RuleMetadata::new(
        "studio",
        "studio/debug",
        "Debug mode",
        "Check shipped mode",
        Severity::Info,
    );
    mode.fixable = true;
    mode.category = RuleCategory::Performance;
    mode.confidence = Confidence::Medium;
    Studio {
        reads,
        mode: Rule::new(mode, |ctx: &FileContext, out| {
            if ctx.text() == Some("debug") {
                let mut hit = out.report(ctx.location(Span::new(0, 5)), "Debug build");
                hit.severity(Severity::Warning)
                    .hint(Hint::new("Review before shipping"));
                assert_eq!(hit.fix(mode_fix()), Ok(()));
            }
        }),
        scenes: [
            Rule::new(
                scene_rule("studio/empty", "No scenes"),
                |names: &[String], out| {
                    if names.is_empty() {
                        let mut hit = out.report(Location::file("scenes"), "Add a scene");
                        assert_eq!(hit.fix(mode_fix()), Err(mode_fix()));
                    }
                },
            ),
            Rule::new(
                scene_rule("studio/menu", "Missing menu"),
                |names: &[String], out| {
                    if !names.iter().any(|name| name == "Menu") {
                        out.report(Location::file("scenes"), "Add Menu");
                    }
                },
            ),
        ],
    }
}

impl Linter for Studio {
    fn name(&self) -> &'static str {
        "studio"
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        std::iter::once(self.mode.metadata())
            .chain(self.scenes.iter().map(Rule::metadata))
            .cloned()
            .collect()
    }
    fn expects_source(&self, path: &Utf8Path, cfg: &LintpileConfig) -> bool {
        path == "mode" && self.mode.enabled(cfg)
    }
    fn check_file(&self, ctx: &FileContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        let mut output = WorkspaceAnalysis::default();
        if self.expects_source(&ctx.rel_path, cfg) {
            self.mode.evaluate(cfg, || Some(ctx), &mut output);
        }
        output.diagnostics
    }
    fn analyze_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> WorkspaceAnalysis {
        let mut output = WorkspaceAnalysis::default();
        Rule::evaluate_all(
            &self.scenes,
            cfg,
            || {
                self.reads.fetch_add(1, Ordering::Relaxed);
                let file = ctx.files.iter().find(|f| f.rel_path == "scenes")?;
                let text = ctx.read_text(file, cfg)?;
                Some(text.lines().map(str::to_owned).collect::<Vec<_>>())
            },
            &mut output,
        );
        output
    }
}

#[test]
fn share_only_when_needed_and_distinguish_empty_from_unavailable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let reads = Arc::new(AtomicUsize::new(0));
    let engine = Engine::new(vec![Box::new(studio(reads.clone()))]);
    let provider = FsProvider::new(root.clone());
    let mut cfg = LintpileConfig::default();
    let run = |cfg: &LintpileConfig| {
        engine.run(
            &root,
            cfg,
            &provider,
            &RunOptions {
                no_cache: true,
                ..RunOptions::default()
            },
        )
    };
    fs::write(root.join("mode"), "release")?;
    assert_eq!(run(&cfg)?.metrics.source_coverage.partial_inventories, 0);
    cfg.targets.insert("unity".into(), "2022.3.5f1".into());
    for id in ["studio/empty", "studio/menu"] {
        cfg.rules.insert(id.into(), RuleSeverityOverride::Off);
    }
    assert_eq!(run(&cfg)?.metrics.source_coverage.partial_inventories, 0);
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    cfg.rules.remove("studio/empty");
    assert_eq!(run(&cfg)?.metrics.source_coverage.partial_inventories, 1);
    fs::write(root.join("scenes"), "")?;
    let empty = run(&cfg)?;
    assert_eq!(empty.metrics.source_coverage.partial_inventories, 0);
    assert_eq!(empty.diagnostics.len(), 1);
    assert_eq!(empty.diagnostics[0].rule_id, "studio/empty");
    assert!(empty.diagnostics[0].fix.is_none());
    cfg.rules
        .insert("studio/menu".into(), RuleSeverityOverride::Error);
    let both = run(&cfg)?;
    let mut hits: Vec<_> = both
        .diagnostics
        .iter()
        .map(|hit| (hit.rule_id.as_str(), hit.severity))
        .collect();
    hits.sort_unstable();
    assert_eq!(
        hits,
        [
            ("studio/empty", Severity::Warning),
            ("studio/menu", Severity::Error)
        ]
    );
    assert_eq!(reads.load(Ordering::Relaxed), 3);
    fs::write(root.join("scenes"), "Menu\n")?;
    assert_eq!(run(&cfg)?.diagnostics.len(), 0);
    Ok(())
}

#[test]
fn bound_file_diagnostic_obeys_engine_fix_policy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
    let engine = Engine::new(vec![Box::new(studio(Arc::default()))]);
    let provider = FsProvider::new(root.clone());
    let cfg = LintpileConfig::default();
    let path = root.join("mode");
    fs::write(&path, "debug")?;
    let run = |unsafe_fixes| {
        engine.run(
            &root,
            &cfg,
            &provider,
            &RunOptions {
                apply_fixes: true,
                unsafe_fixes,
                ..RunOptions::default()
            },
        )
    };
    let result = run(false)?;
    assert_eq!(fs::read(&path)?, b"debug");
    assert_eq!(result.diagnostics.len(), 1);
    let hit = &result.diagnostics[0];
    let catalog = engine.all_rules();
    let meta = catalog.iter().find(|m| m.id == "studio/debug").unwrap();
    assert_eq!(hit.rule_id, meta.id);
    assert_eq!(hit.linter, "studio");
    assert_eq!(hit.category, RuleCategory::Performance);
    assert_eq!(hit.confidence, Confidence::Medium);
    assert_eq!(hit.severity, Severity::Warning);
    assert_eq!(hit.hint, Some(Hint::new("Review before shipping")));
    assert_eq!(hit.location.span, Some(Span::new(0, 5)));
    assert_eq!(hit.fix, Some(mode_fix()));
    let applied = run(true)?;
    assert_eq!(applied.fix_summaries.len(), 1);
    assert_eq!(applied.fix_summaries[0].edits_applied, 1);
    assert_eq!(fs::read(&path)?, b"release");
    let stable = run(true)?;
    assert_eq!(stable.diagnostics.len(), 0);
    assert_eq!(stable.fix_summaries.len(), 0);
    assert_eq!(fs::read(&path)?, b"release");
    Ok(())
}

#[test]
fn independent_workspace_check_cannot_clear_a_prior_gap() {
    let inventory = WorkspaceContext::with_memory_fs(".".into(), Vec::new());
    let mut result = WorkspaceAnalysis::default();
    let cfg = LintpileConfig::default();
    let rule = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/workspace",
            "Empty workspace",
            "Require content",
            Severity::Warning,
        ),
        |ctx: &WorkspaceContext, out| {
            if ctx.files.is_empty() {
                out.report(Location::file(ctx.root.clone()), "No content");
            }
        },
    );
    rule.evaluate(&cfg, || None::<&WorkspaceContext>, &mut result);
    rule.evaluate(&cfg, || Some(&inventory), &mut result);
    assert_eq!(result.inventory, lintpile_core::Inventory::Partial);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].rule_id, "studio/workspace");
}
