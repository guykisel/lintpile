//! Exercise the runner without a CLI, a real pack or a process-wide subscriber.
use std::fs;

use anyhow::Result;
use camino::Utf8Path;
use lintpile_core::{
    Baseline, Diagnostic, FileContext, Linter, LintpileConfig, RuleMetadata, Severity, Span,
    VcsSetting,
};
use lintpile_runner::{check, Checked, Gate, Invocation, Options, Selection};
use lintpile_telemetry::Enforcement;

struct Probe;

impl Linter for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![RuleMetadata::new(
            self.name(),
            "probe/hero",
            "Hero",
            "test",
            Severity::Warning,
        )]
    }

    fn expects_source(&self, _: &Utf8Path, _: &LintpileConfig) -> bool {
        true
    }

    fn check_file(&self, ctx: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        vec![Diagnostic::new(
            "probe/hero",
            self.name(),
            Severity::Warning,
            "test",
            ctx.location(Span::new(0, 0)),
        )]
    }
}

fn run(cwd: &Utf8Path, gate: Gate) -> Result<Checked> {
    check(
        Invocation {
            cwd,
            config: None,
            vcs: Some(VcsSetting::None),
            selection: Selection::Paths(vec!["hero.txt".into()]),
        },
        Options::default(),
        gate,
        |cfg| {
            cfg.telemetry.jsonl_path = Some(cwd.join("trace.jsonl"));
            Ok(())
        },
        |_, _| Ok(vec![Box::new(Probe)]),
    )
}

#[test]
fn saved_check_uses_project_policy_but_does_not_write() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = Utf8Path::from_path(temp.path()).expect("UTF-8 temp path");
    let cwd = root.join("game");
    fs::create_dir(&cwd)?;
    fs::write(cwd.join("hero.txt"), "hero")?;
    let config = root.join("lintpile.toml");
    fs::write(&config, "not valid TOML")?;
    assert!(run(&cwd, Gate::default()).is_err());
    fs::write(
        &config,
        "[workspace]\ncache_dir = 'cache'\n[telemetry]\nenabled = true\n",
    )?;
    let first = run(&cwd, Gate::default())?;
    assert_eq!(first.result.metrics.enforcement, Enforcement::Pass);
    assert_eq!(first.result.diagnostics.len(), 1);
    assert_eq!(
        first.result.diagnostics[0].location.path,
        Utf8Path::new("game/hero.txt")
    );
    let strict = Gate {
        fail_on: Some(Severity::Warning),
        ..Gate::default()
    };
    assert_eq!(
        run(&cwd, strict)?.result.metrics.enforcement,
        Enforcement::Block
    );
    let shadow = Gate {
        shadow: true,
        ..strict
    };
    assert_eq!(
        run(&cwd, shadow)?.result.metrics.enforcement,
        Enforcement::Shadow
    );
    assert!(!cwd.join("trace.jsonl").exists());
    assert!(!root.join("cache").exists());
    assert_eq!(fs::read(cwd.join("hero.txt"))?, b"hero");
    Baseline::from_diagnostics(&first.result.diagnostics).save(&root.join("base.json"))?;
    fs::write(&config, "[workspace]\nbaseline = 'base.json'\n")?;
    let filtered = run(&cwd, strict)?;
    assert_eq!(filtered.result.diagnostics.len(), 0);
    assert_eq!(filtered.result.metrics.enforcement, Enforcement::Pass);
    Ok(())
}

#[test]
fn require_source_is_independent_of_findings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = Utf8Path::from_path(temp.path()).expect("UTF-8 temp path");
    fs::write(root.join("lintpile.toml"), "")?;
    fs::write(root.join("hero.txt"), [0xff])?;
    let gate = Gate {
        require_source: true,
        ..Gate::default()
    };
    let strict = run(root, gate)?;
    assert!(strict.result.metrics.source_coverage.incomplete());
    assert_eq!(strict.result.metrics.enforcement, Enforcement::Block);
    assert_eq!(
        run(root, Gate::default())?.result.metrics.enforcement,
        Enforcement::Pass
    );
    Ok(())
}

#[test]
fn empty_paths_cannot_select_the_project() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cwd = Utf8Path::from_path(temp.path()).expect("UTF-8 temp path");
    for paths in [vec![], vec!["".into()]] {
        let result = check(
            Invocation {
                cwd,
                config: None,
                vcs: Some(VcsSetting::None),
                selection: Selection::Paths(paths),
            },
            Options::default(),
            Gate::default(),
            |_| Ok(()),
            |_, _| panic!("must reject before pack registration"),
        );
        assert!(result.is_err());
    }
    Ok(())
}

#[test]
fn stale_invocation_cannot_select_an_ancestor_workspace() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = Utf8Path::from_path(temp.path()).expect("UTF-8 temp path");
    let game = root.join("game");
    let hero = root.join("hero.txt");
    let config = root.join("lintpile.toml");
    fs::write(&hero, "hero")?;
    let workspace = |cwd| Invocation {
        cwd,
        config: None,
        vcs: Some(VcsSetting::None),
        selection: Selection::Workspace,
    };
    let reject_invalid = || {
        for cwd in [game.as_path(), hero.as_path(), Utf8Path::new(".")] {
            let err = check(
                workspace(cwd),
                Options::default(),
                Gate::default(),
                |_| panic!("invalid directory reached configuration"),
                |_, _| panic!("invalid directory reached pack registration"),
            )
            .err()
            .expect("invalid invocation must not return a policy result");
            assert!(err.to_string().contains("invocation directory"), "{err}");
        }
    };
    reject_invalid();
    fs::write(&config, "invalid TOML")?;
    reject_invalid();
    for (pattern, expected) in [("*.txt", Enforcement::Block), ("*.lua", Enforcement::Pass)] {
        fs::write(
            &config,
            format!(
                "[workspace]\ninclude = ['{pattern}']\n[policy]\nfail_on_severity = 'warning'\n"
            ),
        )?;
        fs::create_dir(&game)?;
        let valid = check(
            workspace(&game),
            Options::default(),
            Gate::default(),
            |_| Ok(()),
            |_, _| Ok(vec![Box::new(Probe)]),
        )?;
        assert_eq!(valid.result.metrics.enforcement, expected);
        fs::remove_dir(&game)?;
        reject_invalid();
    }
    Ok(())
}

#[test]
fn two_native_registrations_cannot_share_even_identical_metadata() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cwd = Utf8Path::from_path(temp.path()).unwrap();
    fs::write(cwd.join("lintpile.toml"), "")?;
    let packs = || -> Vec<Box<dyn Linter>> { vec![Box::new(Probe), Box::new(Probe)] };
    let error = check(
        Invocation {
            cwd,
            config: None,
            vcs: Some(VcsSetting::None),
            selection: Selection::Workspace,
        },
        Options::default(),
        Gate::default(),
        |_| Ok(()),
        |_, _| Ok(packs()),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("probe/hero"), "{error}");
    let cfg = LintpileConfig::default();
    let audit = lintpile_engine::rule_tests::audit_rules(cwd, &packs(), &cfg)?;
    assert_eq!(audit.findings[0].code, "rule-audit/duplicate-id");
    assert!(audit.rules.is_empty());
    let error =
        lintpile_engine::rule_tests::run_inline_rule_tests(cwd, &packs(), &cfg).unwrap_err();
    assert!(error.is::<lintpile_core::rule::DuplicateRule>());
    Ok(())
}
