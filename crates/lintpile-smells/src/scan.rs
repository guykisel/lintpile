//! Match eligible YAML rules without changing rule-major diagnostic and edit order.

use std::cell::OnceCell;

use ast_grep_core::matcher::MatcherExt;
use ast_grep_core::{Language, Matcher};
use ast_grep_language::SupportLang;
use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, RuleCategory, Span};
use lintpile_syntax::python_bindings::{Binding, Bindings};

use super::{
    fix, map_sg_severity, CompiledYamlRule, LintpileRuleExt, PythonCalleeBinding, LINTER_NAME,
};

pub(super) type YamlDoc = ast_grep_core::tree_sitter::StrDoc<SupportLang>;

#[derive(Clone, Copy)]
pub(super) enum CallBinding {
    Callee(PythonCalleeBinding),
    Receiver(PythonCalleeBinding),
}

impl CallBinding {
    pub(super) fn compile(
        rule: &ast_grep_config::RuleConfig<SupportLang>,
        ext: &LintpileRuleExt,
    ) -> anyhow::Result<Option<Self>> {
        let guard = match (ext.python_callee_binding, ext.python_receiver_binding) {
            (None, None) => return Ok(None),
            (Some(binding), None) => Self::Callee(binding),
            (None, Some(binding)) => Self::Receiver(binding),
            (Some(_), Some(_)) => anyhow::bail!(
                "rule {}: choose either python_callee_binding or python_receiver_binding",
                rule.id
            ),
        };
        let calls_only = rule.language == SupportLang::Python
            && rule.matcher.potential_kinds().is_some_and(|kinds| {
                kinds.count() == 1
                    && kinds.contains(usize::from(SupportLang::Python.kind_to_id("call")))
            });
        anyhow::ensure!(
            calls_only && rule.fixer.is_empty(),
            "rule {}: {} requires a Python call selector without a fix",
            rule.id,
            match guard {
                Self::Callee(_) => "python_callee_binding",
                Self::Receiver(_) => "python_receiver_binding",
            }
        );
        Ok(Some(guard))
    }
}

// Never share a binding index across trees, even for identical source bytes.
#[derive(Default)]
struct Evidence<'a>(OnceCell<Option<Bindings<'a>>>);

impl<'a> Evidence<'a> {
    fn accepts(
        &self,
        root: &ast_grep_core::Node<'a, YamlDoc>,
        rule: &CompiledYamlRule,
        matched: &ast_grep_core::NodeMatch<'a, YamlDoc>,
    ) -> bool {
        let Some(guard) = rule.binding else {
            return true;
        };
        let Some(function) = matched.field("function") else {
            return false;
        };
        let (name, required) = match guard {
            CallBinding::Callee(binding) => (function, binding),
            CallBinding::Receiver(binding) => {
                if function.kind() != "attribute" {
                    return false;
                }
                let Some(receiver) = function.field("object") else {
                    return false;
                };
                (receiver, binding)
            }
        };
        if name.kind() != "identifier" {
            return false;
        }
        let Some(index) = self.0.get_or_init(|| Bindings::collect(root)) else {
            return false;
        };
        let binding = index.lookup(&name);
        match required {
            PythonCalleeBinding::Import => matches!(binding, Binding::Import(_)),
            PythonCalleeBinding::Parameter => matches!(binding, Binding::Parameter(_)),
        }
    }
}

pub(super) fn run_yaml_rules(
    ctx: &FileContext,
    root: &ast_grep_core::Node<'_, YamlDoc>,
    rules: &[&CompiledYamlRule],
    comments: &OnceCell<Vec<Span>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let _scan = tracing::debug_span!("lintpile::yaml_scan", rules = rules.len()).entered();
    // CombinedScan would apply ast-grep-ignore before Lintpile's suppression policy.
    // Index only the eligible rules, not the tree. Keep DFS order within each rule.
    let evidence = Evidence::default();
    let mut by_kind: Vec<Vec<usize>> = Vec::new();
    let mut hits = Vec::with_capacity(rules.len());
    for (index, rule) in rules.iter().enumerate() {
        hits.push(Vec::new());
        // RuleConfig requires potential kinds. If that changes, never drop a rule.
        let Some(kinds) = rule.config.matcher.potential_kinds() else {
            run_single_yaml_rule(ctx, root, rule, comments, &mut hits[index]);
            continue;
        };
        // Count rule selection separately from time spent in the shared walk.
        let _index =
            tracing::debug_span!("lintpile::yaml_rule_index", rule = %rule.config.id).entered();
        for kind in &kinds {
            if kind >= by_kind.len() {
                by_kind.resize_with(kind + 1, Vec::new);
            }
            by_kind[kind].push(index);
        }
    }
    for node in root.dfs() {
        let Some(indices) = by_kind.get(usize::from(node.kind_id())) else {
            continue;
        };
        for &index in indices {
            let rule = rules[index];
            if let Some(matched) = rule.config.matcher.match_node(node.clone())
                && evidence.accepts(root, rule, &matched)
            {
                hits[index].push(yaml_diagnostic(ctx, rule, comments, &matched));
            }
        }
    }
    // Preserve rule order for diagnostics and competing edits.
    diagnostics.extend(hits.into_iter().flatten());
}

pub(super) fn run_single_yaml_rule(
    ctx: &FileContext,
    root: &ast_grep_core::Node<'_, YamlDoc>,
    compiled: &CompiledYamlRule,
    comments: &OnceCell<Vec<Span>>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    visit_matches(root, compiled, |matched| {
        diagnostics.push(yaml_diagnostic(ctx, compiled, comments, matched));
    });
}

pub(super) fn visit_matches(
    root: &ast_grep_core::Node<'_, YamlDoc>,
    compiled: &CompiledYamlRule,
    mut visit: impl FnMut(&ast_grep_core::NodeMatch<'_, YamlDoc>),
) {
    let rule = &compiled.config;
    let _rspan = tracing::debug_span!("lintpile::yaml_rule", rule = %rule.id).entered();
    let evidence = Evidence::default();
    for matched in root.find_all(&rule.matcher) {
        if evidence.accepts(root, compiled, &matched) {
            visit(&matched);
        }
    }
}

fn yaml_diagnostic(
    ctx: &FileContext,
    compiled: &CompiledYamlRule,
    comments: &OnceCell<Vec<Span>>,
    matched: &ast_grep_core::NodeMatch<'_, YamlDoc>,
) -> Diagnostic {
    let rule = &compiled.config;
    let severity = map_sg_severity(&rule.severity);
    let category = compiled.ext.category.unwrap_or(RuleCategory::Smell);
    let confidence = compiled.ext.confidence.unwrap_or(Confidence::High);

    let range = matched.range();
    let span = Span::new(range.start, range.end);
    let loc = ctx.location(span);

    let mut diag = Diagnostic::new(
        rule.id.clone(),
        LINTER_NAME,
        severity,
        rule.get_message(matched),
        loc,
    )
    .with_category(category)
    .with_confidence(confidence);

    if let Some(snippet) = ctx.snippet(span) {
        diag = diag.with_context_fingerprint(snippet);
    }
    if let Some(fix) = fix::build_yaml_fix(compiled, matched, comments) {
        diag = diag.with_fix(fix);
    }
    if let Some(hint) = &compiled.ext.hint {
        diag = diag.with_hint(hint.clone());
    } else if let Some(note) = &rule.note {
        diag = diag.with_hint(Hint::new(note.clone()));
    }
    diag
}

#[cfg(test)]
mod tests {
    use lintpile_core::{FileContext, Linter, LintpileConfig};

    use crate::SmellsLinter;

    #[test]
    fn shared_walk_preserves_rule_order_nested_hits_and_edits() {
        let linter = SmellsLinter::from_yaml_str(
            r"
id: test/unwrap
language: Python
severity: warning
message: Unwrap $ARG
rule:
  pattern: wrapper($ARG)
fix: $ARG
---
id: test/mixed
language: Python
severity: hint
message: Inspect expression
rule:
  any:
    - kind: call
    - kind: integer
",
        )
        .unwrap();
        let cfg = LintpileConfig::default();
        for suffix in ["", "broken(\n"] {
            let ctx = FileContext::from_bytes(
                "demo.py".into(),
                "demo.py".into(),
                format!("0\n# ast-grep-ignore\nwrapper(wrapper(1))\n{suffix}").into_bytes(),
            );
            let actual = linter.check_file(&ctx, &cfg);
            assert_eq!(actual, linter.check_file_unfiltered(&ctx, &cfg).unwrap());
            let hits: Vec<_> = actual
                .iter()
                .filter(|d| d.rule_id.starts_with("test/"))
                .collect();
            assert_eq!(
                hits[0].fix.as_ref().unwrap().edits[0].replacement,
                "wrapper(1)"
            );
            assert_eq!(hits[1].fix.as_ref().unwrap().edits[0].replacement, "1");
            if suffix.is_empty() {
                assert_eq!(hits.len(), 6);
                assert!(hits[2..].iter().all(|d| d.rule_id == "test/mixed"));
            }
        }
    }
}
