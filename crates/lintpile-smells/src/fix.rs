use std::cell::OnceCell;

use ast_grep_language::SupportLang;
use lintpile_core::{Fix, FixSafety, Span, TextEdit};
use tracing::warn;

use super::{collect_syntax_spans, CompiledYamlRule};

fn overlaps_comment(edit: Span, comments: &[Span]) -> bool {
    let first = comments.partition_point(|span| span.end <= edit.start);
    comments
        .get(first)
        .is_some_and(|span| span.start < edit.end)
}

pub(super) fn build_yaml_fix(
    compiled: &CompiledYamlRule,
    matched: &ast_grep_core::NodeMatch<'_, ast_grep_core::tree_sitter::StrDoc<SupportLang>>,
    comments: &OnceCell<Vec<Span>>,
) -> Option<Fix> {
    let rule = &compiled.config;
    if rule.fixer.is_empty() {
        return None;
    }
    let edits: Vec<TextEdit> = rule
        .fixer
        .iter()
        .map(|fixer| {
            let edit = matched.make_edit(&rule.matcher, fixer);
            let replacement = String::from_utf8(edit.inserted_text)
                .inspect_err(|e| {
                    warn!(rule = %rule.id, "non-utf8 fix replacement: {e}");
                })
                .ok()?;
            Some(TextEdit {
                span: Span::new(
                    edit.position,
                    edit.position.checked_add(edit.deleted_length)?,
                ),
                replacement,
            })
        })
        .collect::<Option<_>>()?;
    let mut safety = compiled.ext.safety.unwrap_or(FixSafety::Unsafe);
    if safety == FixSafety::Safe {
        // Use actual edit ranges, which can extend beyond the match. Even
        // copying a comment into a new context may move a directive.
        let spans = comments.get_or_init(|| collect_syntax_spans(matched.root().root(), false));
        if edits.iter().any(|edit| overlaps_comment(edit.span, spans)) {
            safety = FixSafety::Unsafe;
        }
    }
    Some(Fix {
        message: format!("Apply structural rewrite for `{}`", rule.id),
        safety,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SmellsLinter;
    use lintpile_core::{FileContext, Linter, LintpileConfig};

    #[test]
    fn expanded_edit_checks_neighbors_outside_the_match() {
        let linter = SmellsLinter::from_yaml_str(
            "id: test/expand
language: Rust
severity: warning
message: simplify
rule:
  pattern: identity($A)
fix:
  template: '($A)'
  expandStart: {kind: block_comment, stopBy: neighbor}
lintpile:
  safety: safe
",
        )
        .unwrap();
        let text = "fn f() { let a = /* keep */identity(1); }";
        let ctx = FileContext::from_bytes(
            "src/demo.rs".into(),
            "src/demo.rs".into(),
            text.as_bytes().to_vec(),
        );
        let diagnostics = linter.check_file(&ctx, &LintpileConfig::default());
        let fix = diagnostics[0].fix.as_ref().unwrap();
        let span = fix.edits[0].span;
        assert_eq!(&text[span.start..span.end], "/* keep */identity(1)");
        assert_eq!(fix.safety, FixSafety::Unsafe);
    }
}
