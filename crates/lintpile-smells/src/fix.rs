use std::cell::OnceCell;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{Fix, FixSafety, Span, TextEdit};
use lintpile_syntax::{node_has_error, SyntaxNode};
use tracing::warn;

use super::{collect_syntax_spans, CompiledYamlRule};

fn overlaps_comment(edit: Span, comments: &[Span]) -> bool {
    let first = comments.partition_point(|span| span.end <= edit.start);
    comments
        .get(first)
        .is_some_and(|span| span.start < edit.end)
}

// Compare whole tokens in order, including repeated strings, delimiters
// and interpolation. Whitespace between arguments is not literal data.
fn multiline_literals<'a>(
    root: &SyntaxNode<'a>,
) -> impl Iterator<Item = std::borrow::Cow<'a, str>> {
    root.dfs()
        .filter(|node| matches!(node.kind().as_ref(), "string" | "template_string"))
        .map(|node| node.text())
        .filter(|text| text.contains('\n'))
}

// The matcher compares named nodes, but commas can encode missing
// slots. A comma starts a hole only at the start or after another comma.
fn array_holes(root: &SyntaxNode<'_>) -> Vec<(usize, usize)> {
    let mut holes = Vec::new();
    let arrays = root
        .dfs()
        .filter(|node| matches!(node.kind().as_ref(), "array" | "array_pattern"));
    for (ordinal, array) in arrays.enumerate() {
        let mut occupied = false;
        let mut slot = 0;
        for child in array.children() {
            match child.kind().as_ref() {
                "[" | "]" | "comment" => {}
                "," => {
                    if !occupied {
                        holes.push((ordinal, slot));
                    }
                    slot += 1;
                    occupied = false;
                }
                _ => occupied = true,
            }
        }
    }
    holes
}

fn preserves_data(
    compiled: &CompiledYamlRule,
    source: &SyntaxNode<'_>,
    index: usize,
    rendered: &str,
) -> bool {
    if !matches!(source.lang(), SupportLang::Python | SupportLang::JavaScript) {
        return true;
    }
    let check_slots = matches!(source.lang(), SupportLang::JavaScript)
        && (rendered.contains('[') || source.text().contains('['));
    // Even a constant template can be reindented at the match site.
    // Verbatim rendering skips the indentation check, not the slot check.
    let check_strings = rendered.contains('\n')
        && super::template_inputs::fix_template(&compiled.definition, index) != Some(rendered);
    if !check_strings && !check_slots {
        return true;
    }
    // Parse just the proposed fragment using the same grammar. Reuse
    // the original match tree; no second parse of the file per match.
    let replacement = source.lang().ast_grep(rendered);
    let root = replacement.root();
    !node_has_error(&root)
        && (!check_strings || multiline_literals(source).eq(multiline_literals(&root)))
        && (!check_slots || array_holes(source) == array_holes(&root))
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
    let mut safety = compiled.ext.safety.unwrap_or(FixSafety::Unsafe);
    if safety == FixSafety::Safe && compiled.templates.fix.gap(matched).is_some() {
        safety = FixSafety::Unsafe;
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
    if safety == FixSafety::Safe {
        // Use actual edit ranges, which can extend beyond the match. Even
        // copying a comment into a new context may move a directive.
        let spans = comments.get_or_init(|| collect_syntax_spans(matched.root().root(), false));
        if edits.iter().enumerate().any(|(index, edit)| {
            overlaps_comment(edit.span, spans)
                || !preserves_data(compiled, matched.get_node(), index, &edit.replacement)
        }) {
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
    fn count_slots_per_array_not_commas_in_nested_expressions() {
        let tree = SupportLang::JavaScript
            .ast_grep("const [,x] = [, fn(1, 2),, [1,], [,,], /* empty */ ,];");
        assert_eq!(
            array_holes(&tree.root()),
            [(0, 0), (1, 0), (1, 2), (1, 5), (3, 0), (3, 1)]
        );
    }

    #[test]
    fn literal_templates_and_multiline_call_layout_have_different_risks() {
        for (lang, path, suite, quote, end) in [
            ("Python", "scene.py", "def f():", "\"\"\"", ""),
            ("JavaScript", "scene.js", "function f() {", "`", "}"),
        ] {
            let call = r#"old("one\ntwo")"#;
            let text = format!("{call}\n{suite}\n    {call}\n{end}");
            let ctx = FileContext::from_bytes(path.into(), path.into(), text.into_bytes());
            let literal = format!("new_api({quote}one\ntwo{quote})");
            let layout = "new_api(\n  \"one\\ntwo\"\n)";
            for (fix, nested) in [
                (serde_json::json!(literal), FixSafety::Unsafe),
                (serde_json::json!({"template":literal}), FixSafety::Unsafe),
                (
                    serde_json::json!([{"title":"rename", "template":literal}]),
                    FixSafety::Unsafe,
                ),
                (serde_json::json!(layout), FixSafety::Safe),
            ] {
                let yaml = format!(
                    "id: test/rename\nlanguage: {lang}\nseverity: warning\nmessage: rename\nrule:\n  pattern: '{call}'\nfix: {fix}\nlintpile:\n  safety: safe\n"
                );
                let linter = SmellsLinter::from_yaml_str(&yaml).unwrap();
                let hits = linter.check_file(&ctx, &LintpileConfig::default());
                assert_eq!(hits.len(), 2, "{yaml}");
                let outer = hits[0].fix.as_ref().unwrap();
                let inner = hits[1].fix.as_ref().unwrap();
                assert_eq!(outer.safety, FixSafety::Safe);
                assert_eq!(inner.safety, nested, "{yaml}");
                assert_eq!(
                    inner.edits[0].replacement,
                    outer.edits[0].replacement.replace('\n', "\n    ")
                );
            }
        }
    }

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
