//! Match eligible YAML rules without changing rule-major diagnostic and edit order.

use camino::Utf8Path;
use lintpile_core::{
    observation::{Decision, Skip},
    targets_satisfy, LintpileConfig,
};
use std::cell::OnceCell;

use ast_grep_core::matcher::MatcherExt;
use ast_grep_core::{Language, Matcher};
use ast_grep_language::SupportLang;
use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, RuleCategory, Span};
use lintpile_syntax::python_bindings::{Binding, Bindings};

use super::{
    fix, map_sg_severity, CompiledYamlRule, LintpileRuleExt, PythonCalleeBinding, LINTER_NAME,
};

impl CompiledYamlRule {
    pub(super) fn eligibility(
        &self,
        lang: SupportLang,
        path: &Utf8Path,
        config: &LintpileConfig,
    ) -> Result<(), Skip> {
        if self.config.language != lang {
            Err(Skip::Language)
        } else if !self.selected_path(path) {
            Err(Skip::PathOrOff)
        } else if !targets_satisfy(&config.targets, &self.ext.requires) {
            Err(Skip::Target)
        } else {
            Ok(())
        }
    }

    pub(super) fn selected(
        &self,
        ctx: &FileContext,
        lang: SupportLang,
        config: &LintpileConfig,
        prefilter: Option<&str>,
    ) -> bool {
        let result = self
            .eligibility(lang, &ctx.rel_path, config)
            .and_then(|()| {
                if prefilter.is_some_and(|text| !self.passes_prefilter(text)) {
                    Err(Skip::Prefilter)
                } else {
                    Ok(())
                }
            });
        if let Err(reason) = result
            && ctx.watched_rule().is_some()
        {
            ctx.record_decision(&self.config.id, Decision::Skipped(reason));
        }
        result.is_ok()
    }
}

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
    let mut watched = None;
    for (index, rule) in rules.iter().enumerate() {
        hits.push(Vec::new());
        // RuleConfig requires potential kinds. If that changes, never drop a rule.
        let Some(kinds) = rule.config.matcher.potential_kinds() else {
            run_single_yaml_rule(ctx, root, rule, comments, &mut hits[index]);
            continue;
        };
        if ctx.watched_rule() == Some(rule.config.id.as_str()) {
            watched = Some(index);
        }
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
    let (mut calls, mut raw_hits) = (0, 0);
    for node in root.dfs() {
        let Some(indices) = by_kind.get(usize::from(node.kind_id())) else {
            continue;
        };
        for &index in indices {
            let rule = rules[index];
            let matched = rule.config.matcher.match_node(node.clone());
            if watched == Some(index) {
                calls += 1;
                raw_hits += usize::from(matched.is_some());
            }
            if let Some(matched) = matched
                && evidence.accepts(root, rule, &matched)
            {
                hits[index].push(yaml_diagnostic(ctx, rule, comments, &matched));
            }
        }
    }
    if let Some(index) = watched {
        ctx.record_decision(
            &rules[index].config.id,
            Decision::Evaluated {
                matcher_calls: Some(calls),
                matches: raw_hits,
            },
        );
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
    let matches = visit_matches(root, compiled, |matched| {
        diagnostics.push(yaml_diagnostic(ctx, compiled, comments, matched));
    });
    ctx.record_decision(
        &compiled.config.id,
        Decision::Evaluated {
            matcher_calls: None,
            matches,
        },
    );
}

pub(super) fn visit_matches(
    root: &ast_grep_core::Node<'_, YamlDoc>,
    compiled: &CompiledYamlRule,
    mut visit: impl FnMut(&ast_grep_core::NodeMatch<'_, YamlDoc>),
) -> usize {
    let mut matches = 0;
    let rule = &compiled.config;
    let _rspan = tracing::debug_span!("lintpile::yaml_rule", rule = %rule.id).entered();
    let evidence = Evidence::default();
    for matched in root.find_all(&rule.matcher) {
        matches += 1;
        if evidence.accepts(root, compiled, &matched) {
            visit(&matched);
        }
    }
    matches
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
