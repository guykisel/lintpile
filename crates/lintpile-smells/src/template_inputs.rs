//! Template inputs are per match, not the union of the rule's alternatives.
use ast_grep_config::RuleConfig;
use ast_grep_core::{meta_var::MetaVariable, replacer::TemplateFix, Language, NodeMatch};
use ast_grep_language::SupportLang;
use serde_yaml::Value;

use super::scan::YamlDoc;

enum Input {
    Single(String),
    Multiple(String),
    Transformed(String),
    Unavailable,
}

#[derive(Default)]
pub(super) struct Inputs(Vec<Input>);

pub(super) enum Gap<'a> {
    Missing(&'static str, &'a str),
    Unavailable,
}

impl Inputs {
    fn template(&mut self, text: &str, lang: SupportLang, transforms: &Value) {
        // TemplateFix exposes names but not kinds. Ask it about one
        // marker run at a time so even $A and $$$A require both bindings.
        let marker = lang.meta_var_char();
        let mut count = 0usize;
        for part in text.split(marker).skip(1) {
            count += 1;
            if part.is_empty() {
                continue;
            }
            let template = TemplateFix::with_transform(&format!("{marker}{part}"), &lang, &[]);
            for name in template.used_vars() {
                if count >= 3 {
                    self.0.push(Input::Multiple(name.into()));
                } else {
                    self.single(name, lang, transforms);
                }
            }
            count = 0;
        }
    }

    fn single(&mut self, name: &str, lang: SupportLang, transforms: &Value) {
        // Walk only reachable dependencies. A transform can synthesize
        // nonempty text from a missing input; its own presence isn't proof.
        let mut name = name.to_owned();
        while let Some(step) = transforms.get(&name) {
            self.0.push(Input::Transformed(name));
            match self.transform_source(step, lang) {
                Some(MetaVariable::Capture(source, _)) => name = source,
                Some(MetaVariable::MultiCapture(source)) => {
                    self.0.push(Input::Multiple(source));
                    return;
                }
                _ => {
                    self.0.push(Input::Unavailable);
                    return;
                }
            }
        }
        self.0.push(Input::Single(name));
    }

    pub(super) fn gap(&self, matched: &NodeMatch<'_, YamlDoc>) -> Option<Gap<'_>> {
        let env = matched.get_env();
        let mut gap = None;
        for input in &self.0 {
            match input {
                Input::Single(name) if env.get_match(name).is_none() => {
                    return Some(Gap::Missing("single", name))
                }
                // get_multiple_matches collapses absent and bound-empty.
                Input::Multiple(name) if env.get_labels(name).is_none() => {
                    return Some(Gap::Missing("variadic", name))
                }
                Input::Transformed(name) if env.get_transformed(name).is_none() => {
                    return Some(Gap::Missing("transformed", name))
                }
                Input::Unavailable => gap = Some(Gap::Unavailable),
                Input::Single(_) | Input::Multiple(_) | Input::Transformed(_) => {}
            }
        }
        gap
    }

    // ast-grep validates transforms and rejects cycles before this point.
    // The public parsed transform exposes the name but erases the source kind.
    // Both supported spellings pass the same source through the language parser.
    fn transform_source(&mut self, step: &Value, lang: SupportLang) -> Option<MetaVariable> {
        let (operation, source) = if let Some(short) = step.as_str() {
            let (op, args) = short.split_once('(')?;
            (op.trim(), args.split_once(',')?.0.trim())
        } else {
            let (op, args) = step.as_mapping()?.iter().next()?;
            (op.as_str()?, args["source"].as_str()?)
        };
        // A rewrite renders in separate child environments that aren't
        // exposed on the outer match. Don't infer bindings from its output.
        if !matches!(operation, "substring" | "replace" | "convert") {
            self.0.push(Input::Unavailable);
        }
        lang.extract_meta_var(&lang.pre_process_pattern(source))
    }
}

pub(super) struct Templates {
    pub(super) message: Inputs,
    pub(super) fix: Inputs,
}

impl Templates {
    pub(super) fn compile(rule: &RuleConfig<SupportLang>, doc: &Value) -> Self {
        let mut message = Inputs::default();
        let mut fix = Inputs::default();
        let transforms = &doc["transform"];
        message.template(&rule.message, rule.language, transforms);
        for index in 0..rule.fixer.len() {
            if let Some(text) = fix_template(doc, index) {
                fix.template(text, rule.language, transforms);
            } else {
                fix.0.push(Input::Unavailable);
            }
        }
        Self { message, fix }
    }

    pub(super) fn has_inputs(&self) -> bool {
        !self.message.0.is_empty() || !self.fix.0.is_empty()
    }
}

pub(super) fn fix_template(doc: &Value, index: usize) -> Option<&str> {
    let fix = &doc["fix"];
    let template = if fix.is_sequence() { &fix[index] } else { fix };
    template.as_str().or_else(|| template["template"].as_str())
}

#[cfg(test)]
mod tests {
    use crate::SmellsLinter;
    use lintpile_core::{FileContext, FixSafety, Linter, LintpileConfig};

    fn check(rule: &str, fix: &str, source: &str, expected: FixSafety, audit_code: Option<&str>) {
        let yaml = format!(
            "id: test/read
language: Python
severity: warning
{rule}
fix: {fix}
lintpile:
  safety: safe
---
id: test/canary
language: Python
severity: warning
message: Canary
rule: {{pattern: canary()}}
"
        );
        let linter = SmellsLinter::from_yaml_str(&yaml).unwrap();
        let cfg = LintpileConfig::default();
        let ctx =
            FileContext::from_bytes("hud.py".into(), "hud.py".into(), source.as_bytes().to_vec());
        let hits = linter.check_file(&ctx, &cfg);
        assert_eq!(hits, linter.check_file_unfiltered(&ctx, &cfg).unwrap());
        let hit = hits.iter().find(|d| d.rule_id == "test/read").unwrap();
        let edit = hit.fix.as_ref().unwrap();
        assert_eq!(edit.safety, expected, "{yaml} on {source}");
        if fix.starts_with('[') {
            assert_eq!(edit.edits.len(), 2);
        }
        let audits = linter.audit_rules(&[(ctx, cfg)]);
        let warnings = &audits
            .iter()
            .find(|r| r.id == "test/read")
            .unwrap()
            .warnings;
        let gaps: Vec<_> = warnings
            .iter()
            .filter(|(code, _)| code.ends_with("-capture"))
            .collect();
        assert_eq!(
            gaps.first().map(|(code, _)| *code),
            audit_code,
            "{yaml} on {source}: {warnings:?}"
        );
    }

    #[test]
    fn missing_is_not_empty_or_literal() {
        use FixSafety::{Safe, Unsafe};
        let rule = "message: Read
rule:
  any:
    - pattern: show($FIELD)
    - pattern: legacy($$$FIELD)
    - pattern: old($OTHER)";
        let missing = Some("missing-capture");
        check(rule, "read($$$FIELD)", "legacy()", Safe, None);
        check(rule, "read($FIELD)", "legacy(a,b)", Unsafe, missing);
        check(rule, "read($$$FIELD)", "show(hp)", Unsafe, missing);
        check(rule, "read($FIELD,$$$FIELD)", "show(hp)", Unsafe, missing);
        check(rule, "read($$FIELD)", "show(hp)", Safe, None);
        check(rule, r#"read("$5 $lower")"#, "old(hp)", Safe, None);
        check(rule, "{template: read($FIELD)}", "old(hp)", Unsafe, missing);
        for (a, b) in [("FIELD", "OTHER"), ("OTHER", "FIELD")] {
            let list =
                format!("[{{title: A, template: read(${a})}}, {{title: B, template: get(${b})}}]");
            check(rule, &list, "old(hp)", Unsafe, missing);
        }
    }

    #[test]
    fn only_reachable_transform_sources_matter() {
        use FixSafety::{Safe, Unsafe};
        let rule = "message: HUD [$OUT]
rule:
  any:
    - pattern: show($FIELD)
    - pattern: legacy($OTHER)
transform:
  MID:
    replace: {source: $FIELD, replace: '^blank$', by: ''}
  OUT: replace($MID, replace='^$', by='fallback')";
        let missing = Some("missing-capture");
        check(rule, "read($OUT)", "legacy(hp)", Unsafe, missing);
        check(rule, "read($OTHER)", "legacy(hp)", Safe, missing);
        check(rule, "read($OUT)", "show(blank)", Safe, None);
        check(rule, "read($MID)", "show(blank)", Safe, None);
    }

    #[test]
    fn outer_binding_does_not_prove_nested_rewrite_inputs() {
        let rule = "message: Panel [$OUT]
rule:
  pattern: panel($DATA)
transform:
  OUT:
    rewrite: {source: $DATA, rewriters: [rename]}
rewriters:
  - id: rename
    rule:
      any:
        - pattern: show($$$FIELD)
        - pattern: legacy($OTHER)
    fix: 'read($$$FIELD)'";
        let unknown = Some("unverified-capture");
        for source in [
            "panel([show(mp), legacy(hp)])",
            "panel([show(mp), show(    )])",
        ] {
            check(rule, "hud($OUT)", source, FixSafety::Unsafe, unknown);
            check(rule, "hud($DATA)", source, FixSafety::Safe, unknown);
        }
    }
}
