use crate::dialogue;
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
    retired_maps: BTreeSet<String>,
}

pub struct Pack {
    features: BTreeMap<String, bool>,
    retired: BTreeSet<String>,
    input: String,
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
            input,
        })
    }
}

impl Linter for Pack {
    fn name(&self) -> &str {
        "ember"
    }

    fn cache_key(&self) -> &str {
        &self.input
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
        path.extension() == Some("startmap") || path.as_str().ends_with(".dialogue.toml")
    }

    fn check_file(&self, ctx: &FileContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        let Some(text) = ctx.text.as_deref() else {
            return vec![];
        };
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
