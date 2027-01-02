//! Exact membership in a project-declared closed catalog; hints are secondary.
mod extract;

use self::extract::Selector;
use crate::literal_ids::{
    candidates, inventory_enabled, literal_extension, script_language, valid_name,
};
use anyhow::{ensure, Result};
use camino::Utf8Path;
use lintpile_core::{
    config::{IdentifierConfig, IdentifierRecords},
    Confidence, Diagnostic, FileContext, Inventory, LineCol, Linter, LintpileConfig, Location,
    RuleCategory, RuleMetadata, Severity, SnapshotFiles, WorkspaceAnalysis, WorkspaceContext,
};
use std::collections::{BTreeMap, BTreeSet};

const NAME: &str = "identifiers";
const UNKNOWN: &str = "identifiers/unknown";
const INCOMPLETE: &str = "identifiers/incomplete";

const RULES: &[(&str, &str, &str, Confidence)] = &[
    (
        UNKNOWN,
        "Unknown identifier",
        "Check the spelling of a literal reference or add its missing declaration.",
        Confidence::Medium,
    ),
    (
        INCOMPLETE,
        "Incomplete identifier check",
        "Check the configured paths, fields and catalog uniqueness.",
        Confidence::High,
    ),
];

pub struct IdentifierLinter {
    sources: crate::literal_ids::Inventories,
}

impl IdentifierLinter {
    pub fn new(cfg: &LintpileConfig) -> Result<Self> {
        // Validate even disabled declarations, but only request active companions.
        let active = inventory_enabled(cfg, RULES.iter().map(|rule| rule.0));
        let mut sources = crate::literal_ids::Inventories::default();
        for (name, spec) in &cfg.linters.identifiers {
            ensure!(
                cfg.linters.yaml.enabled && valid_name(name, false)
                    && (!spec.calls.is_empty() || !spec.references.is_empty()),
                "linters.identifiers.{name}: enable YAML and supply an ASCII namespace and at least one consumer");
            ensure!(
                spec.calls.iter().collect::<BTreeSet<_>>().len() == spec.calls.len()
                    && spec
                        .references
                        .iter()
                        .map(|r| (&r.path, &r.records, &r.field))
                        .collect::<BTreeSet<_>>()
                        .len()
                        == spec.references.len(),
                "linters.identifiers.{name}: duplicate consumer"
            );
            for source in std::iter::once(Selector::from(&spec.catalog))
                .chain(spec.references.iter().map(Selector::from))
            {
                let extension = literal_extension(source.path);
                let valid_records = match source.records {
                    None => true,
                    Some(IdentifierRecords::Named(key)) => !key.is_empty(),
                    Some(IdentifierRecords::Root { .. }) => extension == Some("json"),
                    Some(IdentifierRecords::Nested { parents, children }) => {
                        extension == Some("json")
                            && !children.is_empty()
                            && parents.as_ref().is_none_or(|key| !key.is_empty())
                    }
                };
                ensure!(
                    !source.field.is_empty() && valid_records && matches!(extension, Some("toml" | "json")),
                    "linters.identifiers.{name}: expected a literal project-relative JSON or TOML file and field (root and nested arrays require JSON)"
                );
                if active {
                    sources.insert(name, source.path);
                }
            }
            for call in &spec.calls {
                ensure!(
                    script_language(&call.path).is_some()
                        && call.function.split('.').all(|s| valid_name(s, true)),
                    "linters.identifiers.{name}: expected a project-relative .py or .js file and dotted or bare API name"
                );
                if active {
                    sources.insert(name, &call.path);
                }
            }
        }
        Ok(Self { sources })
    }
}

impl Linter for IdentifierLinter {
    fn name(&self) -> &'static str {
        NAME
    }

    fn workspace_only(&self, _: &str) -> bool {
        true
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        RULES
            .iter()
            .copied()
            .map(|(id, name, description, confidence)| RuleMetadata {
                id: id.into(),
                name: name.into(),
                description: description.into(),
                confidence,
                linter: NAME.into(),
                default_severity: Severity::Warning,
                category: RuleCategory::Correctness,
                fixable: false,
                tags: vec!["cross-file".into()],
                requires: BTreeMap::new(),
                maturity: lintpile_core::RuleMaturity::Unassessed,
                docs_url: None,
            })
            .collect()
    }

    fn scope_workspace(&self, selected: &dyn Fn(&Utf8Path) -> bool) -> Option<Box<dyn Linter>> {
        Some(Box::new(Self {
            sources: self.sources.select(selected)?,
        }))
    }

    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        self.sources.contains(path)
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        self.is_workspace_manifest(path)
    }

    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        self.analyze_workspace(ctx, cfg).diagnostics
    }

    fn analyze_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> WorkspaceAnalysis {
        let mut analysis = WorkspaceAnalysis::default();
        if self.sources.is_empty() {
            return analysis;
        }
        let inputs = Inputs {
            ctx,
            cfg,
            files: ctx.manifest_files(cfg, self),
            apis: crate::literal_ids::ScriptApis::new(cfg),
        };

        for (name, spec) in &cfg.linters.identifiers {
            if self.sources.includes(name) {
                inputs.check(name, spec, &mut analysis);
            }
        }
        analysis
    }
}

struct Inputs<'a> {
    apis: crate::literal_ids::ScriptApis<'a>,
    ctx: &'a WorkspaceContext,
    cfg: &'a LintpileConfig,
    files: SnapshotFiles<'a>,
}

impl Inputs<'_> {
    fn extract(
        &self,
        source: &str,
        parse: impl FnOnce(&str) -> Option<extract::Values>,
    ) -> Option<Vec<(String, Location)>> {
        let path = Utf8Path::new(source);
        let text = self.files.text(path).ok()?;
        // Parsers yield fields in source order. Walk each prefix once, even
        // when a minified JSON file puts thousands of IDs on a single line.
        let mut cursor = 0;
        let mut pos = LineCol { line: 1, column: 1 };
        let mut values = Vec::new();
        for (id, span) in parse(&text)? {
            for ch in text.get(cursor..span.start)?.chars() {
                if ch == '\n' {
                    pos.line += 1;
                    pos.column = 1;
                } else {
                    pos.column += 1;
                }
            }
            cursor = span.start;
            values.push((id, Location::file(path).with_span(span, Some(pos))));
        }
        Some(values)
    }

    fn incomplete(&self, out: &mut WorkspaceAnalysis, issue: Diagnostic) {
        // The selector check succeeded in finding a problem, but an active
        // membership check could not establish whether the IDs are known.
        if self
            .cfg
            .effective_severity(UNKNOWN, Severity::Warning)
            .is_some()
        {
            out.inventory = Inventory::Partial;
        }
        out.diagnostics.push(issue);
    }

    fn check(&self, name: &str, spec: &IdentifierConfig, out: &mut WorkspaceAnalysis) {
        let catalog = &spec.catalog;
        let inputs = spec
            .references
            .iter()
            .map(|s| s.path.as_str())
            .chain(spec.calls.iter().map(|s| s.path.as_str()));
        // The engine may pass an unrelated path selection without graph context.
        if !self.files.contains_key(Utf8Path::new(&catalog.path))
            && !inputs
                .clone()
                .any(|p| self.files.contains_key(Utf8Path::new(p)))
        {
            return;
        }
        let mut writes = BTreeMap::new();
        // rule-source: identifiers/incomplete validate
        let definitions = self.extract(&catalog.path, |text| Selector::from(catalog).data(text));
        if !definitions.is_some_and(|rows| {
            rows.into_iter()
                .all(|(id, loc)| !id.is_empty() && writes.insert(id, loc).is_none())
        }) {
            let mut issue = Diagnostic::new(
                INCOMPLETE, NAME, Severity::Warning,
                format!("Cannot check `{name}`: verify catalog field {:?}, source availability and unique nonempty IDs", catalog.field),
                Location::file(&catalog.path),
            );
            for path in inputs {
                issue = issue.with_related(Location::file(path), "Dependent reference source");
            }
            self.incomplete(out, issue);
            return;
        }
        let mut reads = BTreeMap::<String, Vec<Location>>::new();
        let data = spec.references.iter().map(|s| {
            (
                &s.path,
                self.extract(&s.path, |text| Selector::from(s).data(text)),
            )
        });
        // A script can fail as a whole, but data selectors on one file can
        // fail independently. Only group calls, within this namespace.
        let mut scripts = BTreeMap::<_, Vec<_>>::new();
        for call in &spec.calls {
            scripts
                .entry(&call.path)
                .or_default()
                .push(call.function.as_str());
        }
        let calls = scripts.into_iter().map(|(path, functions)| {
            (
                path,
                self.extract(path, |text| {
                    extract::calls(
                        text,
                        path,
                        &functions,
                        &self.apis.for_path(Utf8Path::new(path)),
                        &self.ctx.script_calls,
                    )
                }),
            )
        });
        for (path, result) in data.chain(calls) {
            if let Some(rows) = result {
                for (id, loc) in rows {
                    reads.entry(id).or_default().push(loc);
                }
            } else {
                self.incomplete(
                    out,
                    Diagnostic::new(
                        INCOMPLETE,
                        NAME,
                        Severity::Warning,
                        format!("Cannot check `{name}` references: verify the source and selector"),
                        Location::file(path),
                    )
                    .with_related(Location::file(&catalog.path), "Declared catalog"),
                );
            }
        }
        // rule-source: identifiers/unknown lookup
        let external: BTreeSet<_> = spec.external_ids.iter().collect();
        reads.retain(|id, _| !writes.contains_key(id) && !external.contains(id));
        if reads.is_empty() {
            return;
        }
        let suggestions = candidates(&reads, &writes);
        for (id, locations) in &reads {
            let nearby = suggestions
                .get(id.as_str())
                .filter(|s| s.len() == 1)
                .and_then(BTreeSet::first);
            let mut message = format!("Unknown identifier {id:?} in `{name}`");
            let (source, label) = if let Some(key) = nearby {
                message = format!("{message}. Did you mean {key:?}?");
                (writes[*key].clone(), "Similar declaration")
            } else {
                (Location::file(&catalog.path), "Declared catalog")
            };
            for loc in locations {
                out.diagnostics.push(
                    Diagnostic::new(UNKNOWN, NAME, Severity::Warning, &message, loc.clone())
                        .with_confidence(Confidence::Medium)
                        .with_related(source.clone(), label),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::config::{IdentifierCall, IdentifierField};
    use lintpile_test_support::workspace;

    #[test]
    fn duplicate_summary_is_present_but_not_a_definition_or_reference() -> Result<()> {
        let cfg: LintpileConfig = toml::from_str(
            r#"[linters.identifiers.actions]
catalog = { path = "ids.json", field = "name" }
calls = [{ path = "game.js", function = "press" }]
"#,
        )?;
        let linter = IdentifierLinter::new(&cfg)?;
        let catalog = ("ids.json", br#"{"name":"jump"}"#.to_vec());
        let script = ("game.js", b"press('miss');".to_vec());
        for (inputs, path) in [
            (vec![catalog.clone()], "ids.json"),
            (vec![catalog.clone(), script.clone()], "ids.json"),
            (vec![script.clone(), catalog.clone()], "game.js"),
        ] {
            let mut ctx = workspace(inputs);
            lintpile_test_support::with_duplicate_summaries(&mut ctx, path, |ctx| {
                let result = linter.analyze_workspace(ctx, &cfg);
                assert_eq!(result.inventory, Inventory::Partial);
                assert_eq!(result.diagnostics.len(), 1);
                assert_eq!(result.diagnostics[0].rule_id, INCOMPLETE);
                assert_eq!(result.diagnostics[0].location.path, path);
            });
        }
        Ok(())
    }

    #[test]
    fn disabled_identifiers_still_validate_and_register_but_request_no_sources() -> Result<()> {
        let mut cfg: LintpileConfig = toml::from_str(
            r#"[rules]
"identifiers/unknown" = "off"
"identifiers/incomplete" = "off"
[linters.identifiers.actions]
catalog = { path = "actions.json", field = "name" }
references = [{ path = "bindings.toml", field = "action" }]
calls = [{ path = "player.py", function = "press" }]
"#,
        )?;
        let linter = IdentifierLinter::new(&cfg)?;
        let rules = linter.rules();
        for id in ["identifiers/unknown", "identifiers/incomplete"] {
            assert!(rules.iter().any(|rule| rule.id == id));
        }
        for file in ["actions.json", "bindings.toml", "player.py"] {
            let path = Utf8Path::new(file);
            assert!(!linter.is_workspace_manifest(path));
            assert!(!linter.expects_source(path, &cfg));
        }
        let calls = &mut cfg.linters.identifiers.get_mut("actions").unwrap().calls;
        calls.push(calls[0].clone());
        assert!(IdentifierLinter::new(&cfg).is_err());
        Ok(())
    }

    #[test]
    fn unavailable_script_is_one_gap_per_namespace_not_per_function() -> Result<()> {
        for path in ["game.py", "game.js"] {
            let mut cfg = LintpileConfig::default();
            for name in ["actions", "quests"] {
                cfg.linters.identifiers.insert(
                    name.into(),
                    IdentifierConfig {
                        catalog: IdentifierField {
                            path: "ids.json".into(),
                            records: None,
                            field: "name".into(),
                        },
                        references: vec![],
                        calls: ["flags.has", "flags.get"]
                            .map(|function| IdentifierCall {
                                path: path.into(),
                                function: function.into(),
                            })
                            .into(),
                        external_ids: vec![],
                    },
                );
            }
            let linter = IdentifierLinter::new(&cfg)?;
            let check = |script: Option<&str>| {
                let catalog = ("ids.json", br#"{"name":"jump"}"#.to_vec());
                let ctx = workspace(
                    std::iter::once(catalog).chain(script.map(|s| (path, s.as_bytes().to_vec()))),
                );
                linter.check_workspace(&ctx, &cfg)
            };
            for source in [None, Some("flags.get('bad')\n("), Some("\0")] {
                let issues = check(source);
                assert_eq!(issues.len(), 2, "{path}: {source:?}");
                for (issue, name) in issues.iter().zip(["actions", "quests"]) {
                    assert_eq!(issue.rule_id, INCOMPLETE);
                    assert!(issue.message.contains(name));
                    assert_eq!(issue.location.path, path);
                    assert_eq!(issue.related[0].location.path, "ids.json");
                }
            }
            let script = "flags.get('bad')\nflags.has('bad')\nother.has('bad')\n";
            let issues = check(Some(script));
            assert_eq!(issues.len(), 4);
            for pair in issues.as_chunks::<2>().0 {
                assert!(pair.iter().all(|d| d.rule_id == UNKNOWN));
                assert_eq!(pair[0].location.line_col.unwrap().line, 1);
                assert_eq!(pair[1].location.line_col.unwrap().line, 2);
            }
            assert_eq!(check(Some(&script.replace("bad", "jump"))), []);
        }
        Ok(())
    }
}
