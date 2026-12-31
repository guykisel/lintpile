//! Declarative rule contract (docs/decisions.md). An upstream addition needs
//! review, not automatic rejection. Keep these patterns exhaustive: adding a
//! field must prompt review even if the dependency considers it compatible.
use ast_grep_config::{
    SerializableRewriter, SerializableRule, SerializableRuleConfig, SerializableRuleCore,
};
use ast_grep_language::SupportLang;
use lintpile_core::{FileContext, Linter, LintpileConfig};

use super::{LintpileRuleExt, SmellsLinter};

// Compile-time tripwires, not a second parser. These don't cover changes in
// semantics or new forms inside existing fields (e.g. a new transform).
macro_rules! reviewed_fields {
    ($ty:ident $(<$lang:ty>)? { $($field:ident),+ $(,)? }) => {
        const _: fn(&$ty $(<$lang>)?) = |value| {
            let $ty { $($field: _),+ } = value;
        };
    };
}

reviewed_fields!(SerializableRuleConfig<SupportLang> {
    core, fix, rewriters, id, language, message, note, severity, labels,
    files, ignores, url, metadata, unknown_keys,
});
reviewed_fields!(SerializableRuleCore {
    rule,
    constraints,
    utils,
    transform
});
reviewed_fields!(SerializableRule {
    pattern,
    kind,
    regex,
    nth_child,
    range,
    inside,
    has,
    precedes,
    follows,
    all,
    any,
    not,
    matches,
});
reviewed_fields!(SerializableRewriter { id, fix, core });
reviewed_fields!(LintpileRuleExt {
    safety,
    category,
    confidence,
    maturity,
    tags,
    requires,
    triggers,
    hint,
    python_callee_binding,
    python_receiver_binding,
});

const RULE: &str =
    "id: project/review\nlanguage: Python\nmessage: Review this call\nrule: {pattern: 'loop()'}\n";

#[test]
fn control_keys_are_not_executable_rule_options() {
    for extra in [
        "script: helper.py",
        "lintpile: {callback: run}",
        "utils: {helper: {while: true}}",
        "constraints: {ARG: {eval: true}}",
    ] {
        let error = SmellsLinter::from_yaml_str(&format!("{RULE}{extra}\n"))
            .err()
            .expect("unsupported operation must fail to load");
        assert!(
            format!("{error:#}").contains("unknown field"),
            "{extra}: {error:#}"
        );
    }
}

#[test]
fn control_words_are_data_and_relational_descent_is_declarative() {
    let yaml = format!(
        "{RULE}metadata: {{script: helper.py, callback: run}}\n---\n{}",
        r"
id: project/nested
language: Python
message: Review nested calls
rule:
  kind: parenthesized_expression
  matches: wrapped
utils:
  wrapped:
    any:
      - pattern: loop()
      - kind: parenthesized_expression
        has: {matches: wrapped}
"
    );
    let rules = SmellsLinter::from_yaml_str(&yaml).unwrap();
    let source = "((loop()))\n((other()))\n";
    let ctx = FileContext::from_bytes("a.py".into(), "a.py".into(), source.as_bytes().to_vec());
    let hits = rules.check_file(&ctx, &LintpileConfig::default());
    let actual: Vec<_> = hits
        .iter()
        .map(|d| {
            let span = d.location.span.unwrap();
            (d.rule_id.as_str(), &source[span.start..span.end])
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("project/review", "loop()"),
            ("project/nested", "((loop()))"),
            ("project/nested", "(loop())"),
        ]
    );
}
