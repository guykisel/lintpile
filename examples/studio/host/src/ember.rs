use std::collections::BTreeSet;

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
    retired_maps: BTreeSet<String>,
}

pub struct Pack {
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
        vec![RuleMetadata {
            id: ID.into(),
            linter: self.name().into(),
            name: "Retired map".into(),
            description: "The selected start map was retired in Ember 2.".into(),
            default_severity: Severity::Error,
            category: RuleCategory::Correctness,
            confidence: Confidence::High,
            fixable: false,
            tags: vec!["game".into()],
            requires: [("ember".into(), "=2".into())].into(),
            maturity: lintpile_core::RuleMaturity::Unassessed,
            docs_url: None,
        }]
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        path.extension() == Some("startmap")
    }

    fn check_file(&self, ctx: &FileContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        let Some(text) = ctx.text.as_deref() else {
            return vec![];
        };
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
