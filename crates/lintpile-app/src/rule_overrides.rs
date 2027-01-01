use std::fmt::Write;

use anyhow::{bail, Result};
use lintpile_core::{rule::RegisteredPacks, LintpileConfig};

// Bound repeated fuzzy searches for shared configs in a reduced build.
const MAX_DETAILS: usize = 8;

/// Registration, not applicability: a disabled rule or an empty scan is valid.
pub(super) fn validate(cfg: &LintpileConfig, packs: &RegisteredPacks, strict: bool) -> Result<()> {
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
