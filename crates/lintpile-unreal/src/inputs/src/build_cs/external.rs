//! A positive path witness, never a filesystem probe or an absence check.
use super::ungroup;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Confidence, Diagnostic, Hint, LineIndex, Location, RuleCategory, Severity, Span,
    WorkspaceContext,
};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

pub const RULE: &str = "arch/unreal-external-dependency-directory";

pub fn metadata(linter: &str) -> lintpile_core::RuleMetadata {
    lintpile_core::RuleMetadata {
        id: RULE.into(),
        linter: linter.into(),
        name: "Directory registered as an Unreal build dependency file".into(),
        description: "Checks ModuleRules external dependencies against directories witnessed by files in the scan.".into(),
        default_severity: Severity::Warning,
        category: RuleCategory::Architecture,
        confidence: Confidence::Medium,
        fixable: false,
        tags: vec!["unreal".into(), "build".into(), "dependencies".into()],
        requires: BTreeMap::new(),
        maturity: lintpile_core::RuleMaturity::Unassessed,
        docs_url: None,
    }
}

pub struct Registration {
    path: Utf8PathBuf,
    site: Location,
}

// rule-source: arch/unreal-external-dependency-directory lookup
pub fn check(
    linter: &str,
    ctx: &WorkspaceContext,
    registrations: Vec<Registration>,
) -> Vec<Diagnostic> {
    if registrations.is_empty() {
        return Vec::new();
    }
    // A selected descendant proves its parent exists, including the module
    // directory itself. A missing descendant (e.g. sparse checkout) proves nothing.
    let wanted: BTreeSet<_> = registrations.iter().map(|r| r.path.as_path()).collect();
    let mut directories = BTreeSet::new();
    for file in &ctx.files {
        if !file.metadata.is_symlink {
            directories.extend(
                file.rel_path
                    .ancestors()
                    .skip(1)
                    .filter(|p| wanted.contains(p)),
            );
        }
    }
    registrations
        .into_iter()
        .filter(|r| directories.contains(r.path.as_path()))
        .map(|r| diagnostic(linter, r))
        .collect()
}

fn diagnostic(linter: &str, r: Registration) -> Diagnostic {
    let name = if r.path.as_str().is_empty() {
        "."
    } else {
        r.path.as_str()
    };
    Diagnostic::new(
        RULE,
        linter,
        Severity::Warning,
            format!("`{name}` is a directory. UnrealBuildTool expects an external dependency file and may repeatedly refresh its makefile."),
        r.site,
    )
            .with_category(RuleCategory::Architecture)
            .with_confidence(Confidence::Medium)
            .with_hint(Hint::new("Track the relevant input files or a manifest maintained when those inputs change."))
}

fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..u32::try_from(node.named_child_count()).unwrap_or_default())
        .filter_map(move |i| node.named_child(i))
        .filter(|n| !n.is_extra())
}

// Require the ordinary, unqualified ModuleRules declaration. Abstain on
// conflicting declarations rather than guessing which C# binding wins.
pub(super) fn collect(
    root: Node<'_>,
    text: &str,
    path: &Utf8Path,
    lines: &LineIndex,
) -> Vec<Registration> {
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    if !text.contains("ExternalDependencies") || text.contains("\\u") || text.contains("\\U") {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "compilation_unit" | "namespace_declaration" | "declaration_list" => {
                pending.extend(children(node));
            }
            "using_directive" if text[node.byte_range()].contains('=') => return Vec::new(),
            "class_declaration" => {
                if shadows(node, text) {
                    return Vec::new();
                }
                // Recovery in a different type must not discard an intact module.
                if !node.has_error()
                    && !children(node)
                        .any(|n| n.kind() == "modifier" && &text[n.byte_range()] == "partial")
                    && children(node).any(|n| {
                        n.kind() == "base_list"
                            && children(n)
                                .next()
                                .is_some_and(|base| &text[base.byte_range()] == "ModuleRules")
                    })
                {
                    collect_class(node, text, parent, path, lines, &mut found);
                }
            }
            _ => (),
        }
    }
    found
}

fn shadows(node: Node<'_>, text: &str) -> bool {
    node.child_by_field_name("name").is_some_and(|id| {
        !matches!(node.kind(), "member_access_expression" | "argument")
            && matches!(
                text[id.byte_range()].trim_start_matches('@'),
                "ExternalDependencies" | "ModuleDirectory" | "Path" | "ModuleRules"
            )
    })
}

fn collect_class(
    class: Node<'_>,
    text: &str,
    parent: &Utf8Path,
    path: &Utf8Path,
    lines: &LineIndex,
    found: &mut Vec<Registration>,
) {
    let Some(members) = class.child_by_field_name("body") else {
        return;
    };
    let mut pending = vec![members];
    while let Some(n) = pending.pop() {
        if shadows(n, text) {
            return;
        }
        if n.kind() != "method_declaration" {
            pending.extend(children(n));
        }
    }
    for ctor in children(members).filter(|n| n.kind() == "constructor_declaration") {
        let Some(body) = ctor.child_by_field_name("body") else {
            continue;
        };
        let mut aliases = BTreeMap::new();
        for statement in children(body) {
            // Only direct statements. No condition evaluation, deferred bodies,
            // or joining different reaching definitions across branches.
            if matches!(
                statement.kind(),
                "return_statement" | "throw_statement" | "goto_statement"
            ) {
                break;
            }
            // Bound the work of invalidating aliases on each subsequent statement.
            if aliases.len() < 32
                && let Some((name, value)) = local(statement, text)
                && let Some(target) = resolve(value, text, parent, &aliases)
            {
                aliases.insert(name, target);
                continue;
            }
            if statement.kind() == "expression_statement"
                && let Some(call) = children(statement).next()
                && let Some([argument]) = arguments(call, text, "ExternalDependencies", "Add")
                && let Some(target) = resolve(argument, text, parent, &aliases)
            {
                let span = Span::new(call.start_byte(), call.end_byte());
                found.push(Registration {
                    path: target,
                    site: Location::file(path.to_owned())
                        .with_span(span, Some(lines.line_col(text, span.start))),
                });
                continue;
            }
            // Any unmodeled use could change a local (including a ref escape).
            aliases.retain(|name, _| !text[statement.byte_range()].contains(*name));
        }
    }
}

fn local<'a, 't>(statement: Node<'a>, text: &'t str) -> Option<(&'t str, Node<'a>)> {
    if statement.kind() != "local_declaration_statement" {
        return None;
    }
    let decl = children(statement).find(|n| n.kind() == "variable_declaration")?;
    if !matches!(
        &text[decl.child_by_field_name("type")?.byte_range()],
        "string" | "var"
    ) {
        return None;
    }
    let mut vars = children(decl).filter(|n| n.kind() == "variable_declarator");
    let var = vars.next()?;
    if vars.next().is_some() {
        return None;
    }
    Some((
        &text[var.child_by_field_name("name")?.byte_range()],
        children(var).nth(1)?,
    ))
}

fn arguments<'a, const N: usize>(
    call: Node<'a>,
    text: &str,
    receiver: &str,
    method: &str,
) -> Option<[Node<'a>; N]> {
    let member = call.child_by_field_name("function")?;
    if &text[member.child_by_field_name("expression")?.byte_range()] != receiver
        || &text[member.child_by_field_name("name")?.byte_range()] != method
    {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    children(args)
        .map(|arg| {
            if arg.kind() != "argument" || arg.child_by_field_name("name").is_some() {
                return None;
            }
            children(arg).next().map(ungroup)
        })
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

fn resolve(
    node: Node<'_>,
    text: &str,
    parent: &Utf8Path,
    aliases: &BTreeMap<&str, Utf8PathBuf>,
) -> Option<Utf8PathBuf> {
    let base = |n: Node<'_>| match &text[n.byte_range()] {
        "ModuleDirectory" => Some(parent.to_owned()),
        name => aliases.get(name).cloned(),
    };
    let node = ungroup(node);
    if node.kind() == "identifier" {
        return base(node);
    }
    let [root, part] = arguments(node, text, "Path", "Combine")?;
    let name = text[part.byte_range()]
        .strip_prefix('"')?
        .strip_suffix('"')?;
    if name.is_empty()
        || matches!(name, "." | "..")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return None;
    }
    Some(base(root)?.join(name))
}
