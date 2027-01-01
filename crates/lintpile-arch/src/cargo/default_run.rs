//! A package-local declaration check, not workspace feature resolution.
use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    grounded::{derive, Clause},
    records::inspect,
    Confidence, Diagnostic, FileContext, Hint, Inventory, LintpileConfig, Location, RuleCategory,
    RuleMaturity, RuleMetadata, Severity, Span,
};
use serde::Deserialize;
use toml::Spanned;

use crate::{arch_meta, LINTER_NAME};

const RULE: &str = "arch/cargo-default-run-features";
const LEVEL: Severity = Severity::Hint;

pub(crate) fn metadata() -> RuleMetadata {
    RuleMetadata {
        maturity: RuleMaturity::Experimental,
        docs_url: Some("https://github.com/guykisel/lintpile/blob/main/docs/architecture-checks.md#cargo-default-run".into()),
        ..arch_meta(
            RULE,
            "Cargo default binary needs additional features",
            "Checks the explicit default-run binary against the package's local default features.",
            LEVEL,
            Confidence::High,
            &["cargo", "build", "features"],
        )
    }
}

pub(crate) fn active(path: &Utf8Path, config: &LintpileConfig) -> bool {
    path.file_name() == Some("Cargo.toml") && config.effective_severity(RULE, LEVEL).is_some()
}

#[derive(Deserialize)]
struct Manifest {
    package: Package,
    bin: Vec<Binary>,
    features: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Package {
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "default-run")]
    selected: Spanned<String>,
}

#[derive(Deserialize)]
struct Binary {
    name: String,
    #[serde(default, rename = "required-features")]
    required: Vec<Spanned<String>>,
}

// A strong `tool/editor` can also activate the local `tool` feature.
// Count that possible route to avoid claiming a blocker. Neither `dep:tool`
// nor `tool?/editor` activates that local feature on its own. The suffix
// belongs to the dependency, even if a local feature has the same name.
fn local(reference: &str) -> Option<&str> {
    if reference.starts_with("dep:") {
        return None;
    }
    match reference.split_once('/') {
        Some((name, _)) => (!name.ends_with('?')).then_some(name),
        None => Some(reference),
    }
}

fn defaults(features: &BTreeMap<String, Vec<String>>) -> BTreeSet<&str> {
    let mut clauses = BTreeMap::from([(
        None,
        Clause {
            requires: BTreeSet::new(),
            establishes: "default",
        },
    )]);
    for (from, values) in features {
        for (index, value) in values.iter().enumerate() {
            if let Some(name) = local(value)
                && features.contains_key(name)
            {
                clauses.insert(
                    Some((from.as_str(), index)),
                    Clause {
                        requires: BTreeSet::from([from.as_str()]),
                        establishes: name,
                    },
                );
            }
        }
    }
    derive(&clauses, Inventory::Complete)
        .facts()
        .copied()
        .collect()
}

fn location(ctx: &FileContext, value: &Spanned<String>) -> Location {
    let span = value.span();
    ctx.location(Span::new(span.start, span.end))
}

// rule-source: arch/cargo-default-run-features grounded
pub(crate) fn check(ctx: &FileContext, text: &str) -> Option<Diagnostic> {
    // Keep ordinary graph-only manifests on their existing parse path. A
    // quoted TOML key may spell part of either field with Unicode escapes.
    if !(text.contains('\\') || text.contains("default-run") && text.contains("required-features"))
    {
        return None;
    }
    let manifest: Manifest = toml::from_str(text).ok()?;
    let selected = &manifest.package.selected;
    let name = selected.get_ref();
    let mut candidates = manifest.bin.iter().filter(|bin| &bin.name == name);
    let bin = candidates.next()?;
    if candidates.next().is_some() || bin.required.is_empty() {
        return None;
    }
    let enabled = defaults(&manifest.features);
    let gates = inspect(
        &name,
        Inventory::Complete,
        bin.required
            .iter()
            .map(|gate| (&bin.name, gate.span().start, gate)),
        |gate| {
            let key = gate.get_ref();
            if !manifest.features.contains_key(key) {
                Unknown
            } else if enabled.contains(key.as_str()) {
                Covered(())
            } else {
                Missing(gate)
            }
        },
    );
    let Missing(first) = gates.all() else {
        return None;
    };
    let missing = first.evidence.get_ref();
    let message = format!(
        "Default binary `{name}` requires `{missing}`, which the package's default features do not enable."
    );
    let mut hit = Diagnostic::new(RULE, LINTER_NAME, LEVEL, message, location(ctx, first.evidence))
        .with_category(RuleCategory::Architecture)
        .with_confidence(Confidence::High)
        .with_related(location(ctx, selected), "selected by package.default-run")
        .with_hint(Hint::new(
            "Pass the required features to `cargo run` or choose a default binary that needs no extra features.",
        ));
    for other in gates.contrary().iter().skip(1).take(8) {
        hit = hit.with_related(
            location(ctx, other.evidence),
            "also required but not enabled by default",
        );
    }
    Some(hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArchLinter;
    use lintpile_core::{Linter, RuleSeverityOverride};

    fn check_manifest(text: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(
            "Cargo.toml".into(),
            "Cargo.toml".into(),
            text.as_bytes().to_vec(),
        );
        ArchLinter.check_file(&ctx, &LintpileConfig::default())
    }

    const MANIFEST: &str = r#"[package]
name = "game-tools"
default-run = "cook"
[[bin]]
name = "cook"
required-features = ["editor"]
[dependencies]
tool = { path = "tool", optional = true }
[features]
tool = ["dep:tool", "launch"]
launch = ["editor"]
editor = ["launch"]
"#;

    #[test]
    fn default_run_needs_a_root_not_just_a_cycle() {
        assert_eq!(check_manifest(MANIFEST).len(), 1);
        for (defaults, expected) in [
            ("[]", 1),
            ("['editor']", 0),
            ("['launch']", 0),
            ("['tool']", 0),
            ("['dep:tool']", 1),
            ("['tool/editor']", 0),
            ("['dep:tool','tool?/editor']", 1),
        ] {
            let text = format!("{MANIFEST}default = {defaults}\n");
            assert_eq!(check_manifest(&text).len(), expected, "{defaults}");
        }
        let forwarded = MANIFEST.replace("tool = [\"dep:tool\", \"launch\"]\n", "");
        assert_eq!(
            check_manifest(&format!("{forwarded}default = ['tool/editor']\n")).len(),
            1
        );
    }

    #[test]
    fn default_run_ignores_other_tools_and_unknown_gates() {
        for text in [
            MANIFEST.replace("default-run = \"cook\"", ""),
            MANIFEST.replace("default-run = \"cook\"", "default-run = 'play'")
                + "[[bin]]\nname='play'\n",
            MANIFEST.to_owned() + "[[bin]]\nname='cook'\n",
            MANIFEST.replace("[\"editor\"]", "['tool/editor']"),
            MANIFEST.replace("default-run = \"cook\"", "default-run = 'missing'"),
            MANIFEST.to_owned() + "[invalid",
        ] {
            assert_eq!(check_manifest(&text), [], "{text}");
        }
    }

    #[test]
    fn unknown_requirement_does_not_hide_a_local_blocker() {
        let mixed = MANIFEST.replace(
            "required-features = [",
            "required-features = ['tool/editor', ",
        );
        let hits = check_manifest(&mixed);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].message.contains("requires `editor`"));
    }

    #[test]
    fn default_run_requires_its_own_text_even_without_workspace_metrics() {
        let mut cfg = LintpileConfig::default();
        cfg.linters.arch.check_circular_dependencies = false;
        cfg.linters.arch.max_nccd = None;
        let path = Utf8Path::new("tools/Cargo.toml");
        assert!(!ArchLinter.needs_workspace_manifest(path, &cfg));
        assert!(ArchLinter.expects_source(path, &cfg));
        cfg.rules.insert(RULE.into(), RuleSeverityOverride::Off);
        assert!(!ArchLinter.expects_source(path, &cfg));
        let ctx = FileContext::from_bytes(path.into(), path.into(), MANIFEST.as_bytes().to_vec());
        assert_eq!(ArchLinter.check_file(&ctx, &cfg), []);
    }
}
