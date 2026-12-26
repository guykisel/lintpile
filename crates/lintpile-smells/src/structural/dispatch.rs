use super::{BTreeMap, BTreeSet, Node, StrDoc, SupportLang};
type Expr<'a> = Node<'a, StrDoc<SupportLang>>;

fn significant(node: &Expr<'_>) -> bool {
    !matches!(
        node.kind().as_ref(),
        "comment" | "line_comment" | "block_comment"
    )
}

fn unwrapped(mut node: Expr<'_>) -> Option<Expr<'_>> {
    while matches!(
        node.kind().as_ref(),
        "parenthesized_expression" | "condition_clause"
    ) {
        let next = {
            let mut parts = node.children().filter(|n| n.is_named() && significant(n));
            let inner = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            inner
        };
        node = next;
    }
    Some(node)
}

fn is_string_literal(node: &Expr<'_>) -> bool {
    matches!(
        node.kind().as_ref(),
        "string" | "string_literal" | "verbatim_string_literal"
    ) && !node.children().any(|c| c.kind() == "interpolation")
}

// Inspect immediate children, not descendants: reject chained comparisons and
// operators inside operands. Python has no left/right fields on comparisons.
fn binary(condition: Expr<'_>) -> Option<(Expr<'_>, Expr<'_>, Expr<'_>)> {
    let expr = unwrapped(condition)?;
    if !matches!(
        expr.kind().as_ref(),
        "binary_expression" | "comparison_operator" | "boolean_operator"
    ) {
        return None;
    }
    let mut parts = expr.children().filter(significant);
    let left = unwrapped(parts.next()?)?;
    let op = parts.next()?;
    let right = unwrapped(parts.next()?)?;
    if parts.next().is_some()
        || op.is_missing()
        || left.is_missing()
        || right.is_missing()
        || left.is_error()
        || right.is_error()
    {
        return None;
    }
    Some((left, op, right))
}

pub(super) type Counts = BTreeMap<String, (usize, BTreeSet<String>)>;

pub(super) fn collect(condition: Expr<'_>, out: &mut Counts) {
    // Four alternatives in one guard are not four dispatch branches.
    let mut seen = BTreeSet::new();
    // Only follow logical combinations, never calls, closures or arithmetic.
    let mut pending = vec![condition];
    while let Some(node) = pending.pop() {
        let Some((left, op, right)) = binary(node) else {
            continue;
        };
        match op.kind().as_ref() {
            "&&" | "||" | "and" | "or" => pending.extend([left, right]),
            "==" | "===" => {
                let (subject, literal) = match (is_string_literal(&left), is_string_literal(&right))
                {
                    (true, false) => (right, left),
                    (false, true) => (left, right),
                    _ => continue,
                };
                let subject = subject.text().into_owned();
                let (arms, literals) = out.entry(subject.clone()).or_default();
                if seen.insert(subject) {
                    *arms += 1;
                }
                literals.insert(literal.text().into_owned());
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::RULE_STRINGLY_TYPED_BRANCHING;
    use crate::SmellsLinter;
    use lintpile_core::{FileContext, Linter, LintpileConfig, Span};

    #[test]
    fn binary_returns_only_the_immediate_operands() {
        use super::{binary, SupportLang};
        use ast_grep_language::LanguageExt;

        for (source, expected) in [
            ("((a) == (\n# note\n '雪'))", Some(("a", "==", "'雪'"))),
            ("(a == b or b == c)", Some(("a == b", "or", "b == c"))),
            ("a == b == c", None),
            ("f(a == b)", None),
            ("(a == b, c)", None),
        ] {
            let tree = SupportLang::Python.ast_grep(source);
            let root = tree.root();
            assert!(!crate::node_has_error(&root));
            let expr = root.child(0).unwrap().child(0).unwrap();
            let actual = binary(expr).map(|(l, op, r)| {
                (
                    l.text().into_owned(),
                    op.text().into_owned(),
                    r.text().into_owned(),
                )
            });
            assert_eq!(
                actual,
                expected.map(|(l, op, r)| (l.to_owned(), op.to_owned(), r.to_owned())),
                "{source}"
            );
        }
    }

    fn check(ext: &str, condition: &str, count: usize, expected: bool) {
        let chain = (0..count)
            .map(|i| {
                format!(
                    "if ({}) {{ return; }}",
                    condition.replace('@', &i.to_string())
                )
            })
            .collect::<Vec<_>>()
            .join(" else ");
        let src = match ext {
            "ts" => format!("function f(kind: string) {{ {chain} }}"),
            "cs" if expected => format!("class Game {{ void F(string kind) {{ {chain} }} }}"),
            "cpp" if expected => format!("void f(std::string kind) {{ {chain} }}"),
            "cs" => format!("class Game {{ void F(char kind) {{ {chain} }} }}"),
            _ => format!("void f(char kind) {{ {chain} }}"),
        };
        let path = format!("game.{ext}");
        let ctx =
            FileContext::from_bytes(path.clone().into(), path.into(), src.as_bytes().to_vec());
        let hits: Vec<_> = SmellsLinter::from_yaml_str("")
            .unwrap()
            .check_file(&ctx, &LintpileConfig::default())
            .into_iter()
            .filter(|d| d.rule_id == RULE_STRINGLY_TYPED_BRANCHING)
            .collect();
        assert_eq!(hits.len(), usize::from(expected), "{ext}: {condition}");
        if let Some(hit) = hits.first() {
            let start = src.find("if (").unwrap();
            assert_eq!(hit.location.span, Some(Span::new(start, start + 60)));
            assert!(hit.message.contains("`kind`"));
        }
    }

    #[test]
    fn distinguish_literals_from_characters_and_expressions() {
        for ext in ["c", "cs", "cpp"] {
            check(ext, "kind == '@'", 4, false);
        }
        for ext in ["cs", "cpp"] {
            check(ext, "kind == \"@\"", 4, true);
        }
        for condition in [
            "kind === '@'",
            "kind === '@' || kind === 'alias'",
            "enabled && (kind === '@')",
            "kind == \"@\"",
            "((kind) === /* gap */ ('@'))",
            "'k===@' === kind",
        ] {
            check("ts", condition, 4, true);
        }
        for condition in [
            "kind === '@' + suffix + '!'",
            "kind !== '@'",
            "test(kind === '@')",
            "kind === 'same'",
            "kind === `@${x}`",
        ] {
            check("ts", condition, 4, false);
        }
        check("ts", "kind === '@'", 3, false);
        check("ts", "kind === '@' || kind === 'alias'", 3, false);
    }
}
