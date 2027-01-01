use std::fmt::Write;

use anyhow::{bail, Result};
use lintpile_core::{rule::RegisteredPacks, LintpileConfig};

// Bound repeated fuzzy searches for shared configs in a reduced build.
const MAX_DETAILS: usize = 8;

/// Registration, not applicability: a disabled rule or an empty scan is valid.
pub(super) fn validate(cfg: &LintpileConfig, packs: &RegisteredPacks, strict: bool) -> Result<()> {
    if !cfg.rule_tags.is_empty() {
        let mut unused: std::collections::BTreeSet<_> = cfg.rule_tags.overrides.keys().collect();
        for rule in packs.catalog().values() {
            cfg.tag_default(&rule.metadata)?;
            for tag in &rule.metadata.tags {
                unused.remove(tag);
            }
        }
        if !unused.is_empty() {
            let count = unused.len();
            let sample: Vec<_> = unused.into_iter().take(MAX_DETAILS).collect();
            let message = format!("[rule_tags] {count} unregistered tag(s) ignored: {sample:?}");
            if strict {
                bail!("{message}");
            }
            eprintln!("warning: {message}");
        }
    }
    let missing = packs.missing_overrides(cfg);
    if missing.is_empty() {
        return Ok(());
    }
    let mut issues = String::new();
    for &id in missing.iter().take(MAX_DETAILS) {
        if !issues.is_empty() {
            issues.push('\n');
        }
        if let Some(source) = cfg.rule_sources.get(id) {
            write!(issues, "{source:?}: ")?;
        }
        let hint = super::suggestion::hint(id, packs.catalog().keys().map(String::as_str));
        write!(
            issues,
            "[rules] override {id:?} ignored: rule not registered in this run{hint}"
        )?;
    }
    if missing.len() > MAX_DETAILS {
        write!(
            issues,
            "\nand {} more unregistered rule overrides",
            missing.len() - MAX_DETAILS
        )?;
    }
    if strict {
        bail!("{issues}");
    }
    eprintln!("warning: {issues}");
    Ok(())
}
