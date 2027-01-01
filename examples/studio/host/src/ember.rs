use crate::{ability, dialogue};
use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Linter, LintpileConfig, RuleCategory, RuleMetadata,
    Severity, Span,
};
use serde::Deserialize;

const ID: &str = "ember/retired-map";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    ember: Export,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    schema: u32,
    #[serde(default)]
    features: BTreeMap<String, bool>,
    #[serde(default)]
    modes: BTreeMap<String, ability::Mode>,
    retired_maps: BTreeSet<String>,
}

pub struct Pack {
    features: BTreeMap<String, bool>,
    retired: BTreeSet<String>,
    abilities: ability::Catalog,
    key: String,
}

impl Pack {
    pub fn load(input: String, cfg: &LintpileConfig) -> anyhow::Result<Self> {
        let Inventory { ember } = toml::from_str(&input)?;
        if ember.schema != 1 || cfg.targets.get("ember").map(String::as_str) != Some("2") {
            anyhow::bail!("expected Ember target 2 and inventory schema 1");
        }
        anyhow::ensure!(
            ember
                .retired_maps
                .iter()
                .all(|id| !id.is_empty() && !id.contains(['\r', '\n'])),
            "expected nonempty, single-line map IDs"
        );
        Ok(Self {
            features: ember.features,
            retired: ember.retired_maps,
            abilities: ability::Catalog::new(ember.modes, &input)?,
            key: format!("ember-abilities-v1:{input}"),
        })
    }
}

impl Linter for Pack {
    fn name(&self) -> &str {
        "ember"
    }

    fn cache_key(&self) -> &str {
        &self.key
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        [
            (
                ID,
                "Retired map",
                "The selected start map was retired in Ember 2.",
                Severity::Error,
            ),
            (
                ability::INVALID,
                "Invalid ability",
                "The ability needs a matching, complete Ember 2 mode inventory.",
                Severity::Error,
            ),
            (
                ability::IMPOSSIBLE,
                "Impossible activation",
                "No declared state in this mode satisfies the effective ability requirements.",
                Severity::Warning,
            ),
            (
                dialogue::INVALID,
                "Invalid dialogue",
                "The conversation cannot be analyzed as a closed Ember 2 dialogue.",
                Severity::Error,
            ),
            (
                dialogue::UNREACHABLE,
                "Unreachable choice",
                "No reachable state selects this enabled choice in a visited node.",
                Severity::Warning,
            ),
        ]
        .into_iter()
        .map(|(id, name, description, default_severity)| RuleMetadata {
            id: id.into(),
            linter: self.name().into(),
            name: name.into(),
            description: description.into(),
            default_severity,
            category: RuleCategory::Correctness,
            confidence: Confidence::High,
            fixable: false,
            tags: vec!["game".into()],
            requires: [("ember".into(), "=2".into())].into(),
            maturity: if id == ID {
                lintpile_core::RuleMaturity::Unassessed
            } else {
                lintpile_core::RuleMaturity::Experimental
            },
            docs_url: None,
        })
        .collect()
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        path.extension() == Some("startmap")
            || path.as_str().ends_with(".dialogue.toml")
            || path.as_str().ends_with(".ability.toml")
    }

    fn check_file(&self, ctx: &FileContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        let Some(text) = ctx.text.as_deref() else {
            return vec![];
        };
        if ctx.rel_path.as_str().ends_with(".ability.toml") {
            return self.abilities.check(ctx, text);
        }
        if ctx.rel_path.as_str().ends_with(".dialogue.toml") {
            return dialogue::check(ctx, text, &self.features);
        }
        let map = text.trim_end_matches(['\r', '\n']);
        if !self.expects_source(&ctx.rel_path, cfg) || !self.retired.contains(map) {
            return vec![];
        }
        vec![Diagnostic::new(
            ID,
            self.name(),
            Severity::Error,
            format!("Choose a replacement for retired map {map}."),
            ctx.location(Span::new(0, map.len())),
        )]
    }
}
