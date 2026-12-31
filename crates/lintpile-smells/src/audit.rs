use super::{
    detect_ast_lang, scan::run_single_yaml_rule, CompiledYamlRule, FileContext, LanguageExt,
    LintpileConfig, SmellsLinter,
};
use lintpile_core::RuleAudit;
use serde_yaml::Value;
use std::collections::BTreeSet;

pub(super) fn inspect(
    rule: &CompiledYamlRule,
    fixtures: &[(FileContext, LintpileConfig)],
) -> RuleAudit {
    let mut info = RuleAudit {
        id: rule.config.id.clone(),
        origins: rule.origins.clone(),
        changed_override: rule.changed_override,
        ..RuleAudit::default()
    };
    for (ctx, cfg) in fixtures {
        if cfg.linters.yaml.enabled
            && !ctx.is_binary
            && ctx.text().is_some_and(|text| {
                detect_ast_lang(&ctx.rel_path, text, cfg)
                    .is_some_and(|lang| rule.eligible(lang, &ctx.rel_path, cfg))
            })
        {
            info.eligible.insert(ctx.rel_path.clone());
            if rule.templates.has_inputs() {
                inspect_templates(rule, ctx, &mut info);
            }
        }
    }
    let doc = &rule.definition;
    inspect_predicates(&doc["rule"], &mut info);
    let branches = doc["rule"]["any"].as_sequence().map_or(0, Vec::len);
    if branches > 16 {
        info.warnings.push((
            "branch-budget",
            "More than 16 alternatives. Split the rule or test branches separately.".into(),
        ));
    } else if branches > 1 && !info.eligible.is_empty() {
        for index in 0..branches {
            let mut variant = doc.clone();
            if let Some(arms) = variant["rule"]["any"].as_sequence_mut() {
                arms.remove(index);
            }
            let result = serde_yaml::to_string(&variant)
                .ok()
                .and_then(|yaml| SmellsLinter::from_yaml_str(&yaml).ok());
            let Some(other) = result.as_ref().and_then(|l| l.rules.first()) else {
                info.warnings.push((
                    "branch-invalid",
                    format!(
                        "Removing any[{}] fails compilation. Review dependent captures.",
                        index + 1
                    ),
                ));
                continue;
            };
            inspect_variant(rule, other, fixtures, &mut info, index + 1);
        }
    }
    info
}

fn inspect_templates(rule: &CompiledYamlRule, ctx: &FileContext, info: &mut RuleAudit) {
    use super::template_inputs::Gap;
    let Some(grep) = ctx.parse(super::FileGrammar(rule.config.language)) else {
        return;
    };
    super::scan::visit_matches(&grep.root(), rule, |matched| {
        for (kind, inputs) in [
            ("message", &rule.templates.message),
            ("fix", &rule.templates.fix),
        ] {
            let (code, reason) = match inputs.gap(matched) {
                None => continue,
                Some(Gap::Missing(binding, name)) => (
                    "missing-capture",
                    format!("requires a {binding} binding for {name} on this match"),
                ),
                Some(Gap::Unavailable) => (
                    "unverified-capture",
                    "cannot verify all input bindings on this match".to_owned(),
                ),
            };
            let range = matched.range();
            info.warnings.push((
                code,
                format!(
                    "{} bytes {}..{}: {kind} {reason}.",
                    ctx.rel_path, range.start, range.end
                ),
            ));
        }
    });
}

fn inspect_variant(
    rule: &CompiledYamlRule,
    other: &CompiledYamlRule,
    fixtures: &[(FileContext, LintpileConfig)],
    info: &mut RuleAudit,
    branch: usize,
) {
    for (ctx, _) in fixtures {
        if !info.eligible.contains(&ctx.rel_path) {
            continue;
        }
        if let Some((lines, spans_changed)) = branch_changes(ctx, rule, other) {
            if spans_changed {
                info.branch_span_changes
                    .entry(branch)
                    .or_default()
                    .insert(ctx.rel_path.clone());
            }
            let losses = info.branch_losses.entry(branch).or_default();
            if !lines.is_empty() {
                losses.insert(ctx.rel_path.clone(), lines);
            }
        }
    }
    if !info.branch_losses.contains_key(&branch) {
        info.warnings.push((
            "branch-witness",
            format!("Removing any[{branch}] left diagnostics unchanged. Add a distinguishing example or review redundancy."),
        ));
    }
}

fn branch_changes(
    ctx: &FileContext,
    rule: &CompiledYamlRule,
    other: &CompiledYamlRule,
) -> Option<(Vec<usize>, bool)> {
    let text = ctx.text()?;
    let grep = rule.config.language.ast_grep(text);
    let comments = std::cell::OnceCell::new();
    let evaluate = |r| {
        let mut out = Vec::new();
        run_single_yaml_rule(ctx, &grep.root(), r, &comments, &mut out);
        out
    };
    let before = evaluate(rule);
    let after = evaluate(other);
    if before == after {
        return None;
    }
    // Inline ruleid assertions test presence once per line, even for multiple hits.
    let lines = |hits: &[lintpile_core::Diagnostic]| {
        hits.iter()
            .map(|hit| hit.location.line_col.map_or(1, |lc| lc.line))
            .collect::<BTreeSet<_>>()
    };
    let lost = lines(&before).difference(&lines(&after)).copied().collect();
    let spans = |hits: &[lintpile_core::Diagnostic]| {
        let mut spans: Vec<_> = hits
            .iter()
            .map(|hit| hit.location.span.map(|s| (s.start, s.end)))
            .collect();
        spans.sort_unstable();
        spans
    };
    Some((lost, spans(&before) != spans(&after)))
}

// Restrict complement checks to direct siblings. Captures and enclosing
// constraints can affect the semantics, so these are always review signals.
fn inspect_predicates(node: &Value, info: &mut RuleAudit) {
    for key in ["any", "all"] {
        let Some(arms) = node[key].as_sequence() else {
            continue;
        };
        for (i, arm) in arms.iter().enumerate() {
            if arms[..i].contains(arm) {
                info.warnings.push((
                    "duplicate",
                    format!("Review repeated {key} alternative {}", i + 1),
                ));
            }
            if let Some(inverse) = arm
                .get("not")
                .filter(|_| arm.as_mapping().is_some_and(|m| m.len() == 1))
                && arms.contains(inverse)
            {
                let effect = if key == "any" {
                    "universal"
                } else {
                    "contradictory"
                };
                info.warnings.push((
                    "complement",
                    format!(
                        "Review potentially {effect} {key} containing a predicate and its negation"
                    ),
                ));
            }
            inspect_predicates(arm, info);
        }
    }
    for key in ["not", "inside", "has", "precedes", "follows"] {
        if let Some(child) = node.get(key) {
            inspect_predicates(child, info);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_exact_sibling_complements_and_repeats() {
        for (key, effect) in [("all", "contradictory"), ("any", "universal")] {
            let value: Value = serde_yaml::from_str(&format!(
                "{key}: [{{kind: call}}, {{not: {{kind: call}}}}, {{kind: call}}, {{not: {{kind: other}}}}]"
            )).unwrap();
            let mut info = RuleAudit::default();
            inspect_predicates(&value, &mut info);
            assert_eq!(info.warnings.len(), 2);
            assert!(info.warnings[0].1.contains(effect));
            assert_eq!(info.warnings[1].0, "duplicate");
        }
    }
}
