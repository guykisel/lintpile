use super::*;
use lintpile_core::{Diagnostic, FileContext, RuleMetadata};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

struct Probe(Arc<AtomicUsize>, String);

impl Linter for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        self.0.fetch_add(1, Ordering::Relaxed);
        vec![RuleMetadata::new(
            self.name(),
            &self.1,
            "Test",
            "Test",
            Severity::Warning,
        )]
    }

    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        Vec::new()
    }
}

#[test]
fn listing_and_strict_overrides_share_one_project_catalog() -> Result<()> {
    for id in ["probe/one", "probe/two"] {
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("lintpile.toml");
        fs::write(&config, format!("[rules]\n'{id}'='error'\n"))?;
        let calls = Arc::new(AtomicUsize::new(0));
        let cli = Cli::try_parse_from([
            "lintpile",
            "rules",
            "--strict-rule-ids",
            "--config",
            config.to_str().unwrap(),
        ])?;
        let status = dispatch(cli, &|_, _| {
            Ok(RegisteredPacks::new(vec![Box::new(Probe(
                calls.clone(),
                id.into(),
            ))])?)
        })?;
        assert_eq!(status, ExitCode::SUCCESS);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
    Ok(())
}

#[test]
fn reports_keep_registered_order_without_reenumerating_owners() -> Result<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let packs = RegisteredPacks::new(vec![
        Box::new(Probe(calls.clone(), "probe/z".into())),
        Box::new(Probe(calls.clone(), "probe/a".into())),
    ])?;
    let engine = Engine::registered(packs);
    for _ in 0..2 {
        let rules = engine.all_rules();
        assert_eq!(
            rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["probe/a", "probe/z"]
        );
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
    Ok(())
}
