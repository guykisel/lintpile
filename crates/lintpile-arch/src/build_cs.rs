//! Literal module additions in Unreal Build.cs files. Never evaluate build scripts.
pub(super) mod external;

use std::collections::BTreeMap;

use camino::Utf8Path;
use lintpile_core::{LineIndex, Location, Span};
use tree_sitter::{Node, Parser};

pub(super) struct Dependencies {
    pub locations: BTreeMap<String, Location>,
    pub has_errors: bool,
    pub registrations: Vec<external::Registration>,
}

pub(super) fn dependencies(text: &str, path: &Utf8Path) -> Option<Dependencies> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(text, None)?;
    let lines = LineIndex::new(text);
    let mut results = BTreeMap::new();
    let mut pending = vec![tree.root_node()];
    while let Some(node) = pending.pop() {
        if node.kind() == "invocation_expression" {
            for literal in additions(node, text) {
                let value = text[literal.byte_range()]
                    .trim_start_matches('@')
                    .trim_matches('"');
                let span = Span::new(literal.start_byte(), literal.end_byte());
                results.entry(value.to_owned()).or_insert_with(|| {
                    Location::file(path.to_owned())
                        .with_span(span, Some(lines.line_col(text, span.start)))
                });
            }
        }
        push_children(node, text, &mut pending);
    }
    Some(Dependencies {
        locations: results,
        registrations: external::collect(tree.root_node(), text, path, &lines),
        has_errors: tree.root_node().has_error(),
    })
}

fn ungroup(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" && !node.has_error() {
        let mut cursor = node.walk();
        let Some(inner) = node
            .named_children(&mut cursor)
            .find(|child| !child.is_extra())
        else {
            break;
        };
        node = inner;
    }
    node
}

fn active(parent: Node<'_>, child: Node<'_>, text: &str) -> bool {
    if !matches!(
        parent.kind(),
        "if_statement" | "preproc_if" | "preproc_elif"
    ) {
        return true;
    }
    let Some(condition) = parent.child_by_field_name("condition") else {
        return true;
    };
    let alternative = parent.child_by_field_name("alternative");
    match &text[ungroup(condition).byte_range()] {
        "false" => Some(child) == alternative,
        "true" => Some(child) != alternative,
        _ => true,
    }
}

fn additions<'a>(call: Node<'a>, text: &str) -> Vec<Node<'a>> {
    let Some((method, value)) = module_call(call, text) else {
        return Vec::new();
    };
    if method == "Add" {
        return literal(value).into_iter().collect();
    }
    if literal(value).is_some() {
        return Vec::new();
    }
    let mut literals = Vec::new();
    let mut pending = vec![value];
    while let Some(node) = pending.pop() {
        let node = ungroup(node);
        if let Some(item) = literal(node) {
            literals.push(item);
        } else if matches!(
            node.kind(),
            "array_creation_expression"
                | "implicit_array_creation_expression"
                | "object_creation_expression"
                | "initializer_expression"
                | "collection_expression"
                | "collection_element"
                | "expression_element"
                | "preproc_if"
                | "preproc_elif"
                | "preproc_else"
        ) {
            push_children(node, text, &mut pending);
        }
    }
    literals
}

fn push_children<'a>(node: Node<'a>, text: &str, pending: &mut Vec<Node<'a>>) {
    let mut cursor = node.walk();
    let start = pending.len();
    pending.extend(
        node.named_children(&mut cursor)
            .filter(|&child| active(node, child, text)),
    );
    pending[start..].reverse();
}

fn literal(node: Node<'_>) -> Option<Node<'_>> {
    matches!(node.kind(), "string_literal" | "verbatim_string_literal").then_some(node)
}

fn module_call<'a, 's>(call: Node<'a>, text: &'s str) -> Option<(&'s str, Node<'a>)> {
    let member = call.child_by_field_name("function")?;
    let receiver = ungroup(member.child_by_field_name("expression")?);
    let list = if receiver.kind() == "member_access_expression" {
        let object = ungroup(receiver.child_by_field_name("expression")?);
        if &text[object.byte_range()] != "this" {
            return None;
        }
        receiver.child_by_field_name("name")?
    } else {
        receiver
    };
    let name = &text[list.byte_range()];
    if !matches!(
        name,
        "PrivateDependencyModuleNames"
            | "PublicDependencyModuleNames"
            | "DynamicallyLoadedModuleNames"
    ) {
        return None;
    }
    let method = &text[member.child_by_field_name("name")?.byte_range()];
    if !matches!(method, "Add" | "AddRange") {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let arg = args
        .named_children(&mut cursor)
        .find(|n| n.kind() == "argument")?;
    let mut cursor = arg.walk();
    let label = arg.child_by_field_name("name");
    let value = arg
        .named_children(&mut cursor)
        .find(|n| !n.is_extra() && Some(*n) != label)?;
    Some((method, ungroup(value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_edges_survive_trivia_but_not_inactive_branches() {
        let source = r#"
this . PrivateDependencyModuleNames.Add("Spaced");
this./*x*/PrivateDependencyModuleNames.Add("Commented");
PrivateDependencyModuleNames.Add((/* x */ "Grouped"));
PrivateDependencyModuleNames.Add(item: "Named");
PrivateDependencyModuleNames.AddRange((new[] { ("Range") }));
other . PrivateDependencyModuleNames.Add("Wrong");
PrivateDependencyModuleNames.Add((Resolve("Computed")));
if ((false)) PrivateDependencyModuleNames.Add("Dead"); else PrivateDependencyModuleNames.Add("Live");
if ((true)) PrivateDependencyModuleNames.Add("Then"); else PrivateDependencyModuleNames.Add("DeadElse");
#if (false)
PrivateDependencyModuleNames.Add("Excluded");
#else
PrivateDependencyModuleNames.Add("Included");
#endif
"#;
        let deps = dependencies(source, Utf8Path::new("Game.Build.cs"))
            .unwrap()
            .locations;
        assert_eq!(
            deps.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "Commented",
                "Grouped",
                "Included",
                "Live",
                "Named",
                "Range",
                "Spaced",
                "Then"
            ]
        );
        for (name, location) in deps {
            let span = location.span.unwrap();
            assert_eq!(&source[span.start..span.end], format!("\"{name}\""));
        }
    }

    #[test]
    fn collects_additions_not_lookalikes() {
        let text = r#"
// PrivateDependencyModuleNames.Add("Comment");
var sample = @"PublicDependencyModuleNames.Add(""Example"");";
PrivateDependencyModuleNames.Remove("Removed");
OtherPrivateDependencyModuleNames.Add("Other");
PublicDependencyModuleNames.AddRange(["Input", Resolve("Unknown")]);
PrivateDependencyModuleNames.Add(Resolve("Unknown"));
if (false) PublicDependencyModuleNames.Add("Dead"); else PublicDependencyModuleNames.Add("Live");
#if false
PublicDependencyModuleNames.Add("Inactive");
#else
this.DynamicallyLoadedModuleNames.Add(@"Dynamic");
#endif
if (Target.bBuildEditor) PrivateDependencyModuleNames.AddRange(new[] { "Core", /* "Stale" */ "Editor" });
"#;
        let deps = dependencies(text, Utf8Path::new("Game.Build.cs"))
            .unwrap()
            .locations;
        assert_eq!(
            deps.keys().map(String::as_str).collect::<Vec<_>>(),
            ["Core", "Dynamic", "Editor", "Input", "Live"]
        );
        let span = deps["Editor"].span.unwrap();
        assert_eq!(&text[span.start..span.end], "\"Editor\"");
    }
}
