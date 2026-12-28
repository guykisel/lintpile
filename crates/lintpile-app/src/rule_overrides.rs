use std::fmt::Write;

use anyhow::{bail, Result};
use lintpile_core::{Linter, LintpileConfig};

// Bound repeated fuzzy searches for shared configs in a reduced build.
const MAX_DETAILS: usize = 8;

/// Registration, not applicability: a disabled rule or an empty scan is valid.
pub(super) fn validate(
    cfg: &LintpileConfig,
    linters: &[Box<dyn Linter>],
    strict: bool,
) -> Result<()> {
    let (registered, missing) = lintpile_runner::rule_overrides(cfg, linters);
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
        let hint = super::suggestion::hint(id, registered.iter().map(String::as_str));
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
