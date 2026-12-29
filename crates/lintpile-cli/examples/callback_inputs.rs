//! Repository-only boundary for written paths, complementary to direct imports.
//! No claim that unresolved calls are safe or that a candidate path executes.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{coverage::Coverage, graph::Witness};
use lintpile_syntax::{rust_calls::WrittenCalls, SyntaxNode};
use std::fmt::Write;

const LOADER: &str = "lintpile_core::rule_sources::layers";

fn host(name: &str) -> bool {
    matches!(
        name,
        LOADER | "std::env::var" | "std::env::var_os" | "std::env::vars" | "std::env::vars_os"
    ) || name.starts_with("std::fs::")
}

fn chain(root: &str, path: Witness<'_, String, (), ()>) -> String {
    let mut message = root.to_owned();
    for edge in std::iter::once(path.first).chain(path.rest) {
        let _ = write!(message, " -> {}", edge.to);
        if let Some(span) = edge.site.span {
            let _ = write!(message, " (bytes {}..{})", span.start, span.end);
        }
    }
    message
}

fn callbacks(root: &SyntaxNode<'_>, pack: &str) -> Option<Vec<String>> {
    let mut implementations = root.named_children().filter(|n| {
        n.kind() == "impl_item"
            && n.field("trait").is_some_and(|t| t.text() == "Linter")
            && n.field("type").is_some_and(|t| t.text() == pack)
    });
    let body = implementations.next()?.field("body")?;
    let mut methods = Vec::new();
    for item in body
        .named_children()
        .filter(|n| n.kind() == "function_item")
    {
        methods.push(format!("{pack}::{}", item.field("name")?.text()));
    }
    (implementations.next().is_none() && methods.contains(&format!("{pack}::check_file")))
        .then_some(methods)
}

/// Require the roots themselves. Reject a supported chain even when there
/// are unrelated gaps. Leave setup and indirect receiver calls to other checks.
pub fn check(text: &str, path: &str, pack: &str) -> Result<(), String> {
    let tree = SupportLang::Rust.ast_grep(text);
    let root = tree.root();
    let calls = WrittenCalls::collect(&root, path).ok_or("unsupported Rust syntax")?;
    let roots = callbacks(&root, pack)
        .ok_or_else(|| format!("expected one Linter impl with check_file for {pack}"))?;
    for start in roots {
        let paths = calls
            .paths_from(&start)
            .ok_or_else(|| format!("missing or ambiguous callback {start}"))?;
        for end in calls.targets().iter().filter(|target| host(target)) {
            if let Coverage::Covered(witness) = paths.witness(end) {
                let route = chain(&start, witness);
                return Err(format!("possible host access: {route}; use the analysis context or pass inputs from setup"));
            }
        }
    }
    Ok(())
}

#[cfg(not(test))]
fn main() -> Result<(), String> {
    for (name, pack) in [
        ("smells", "SmellsLinter"),
        ("files", "FilesLinter"),
        ("arch", "ArchLinter"),
        ("unreal", "UnrealLinter"),
    ] {
        let path = format!("crates/lintpile-{name}/src/lib.rs");
        let text = std::fs::read_to_string(&path).map_err(|err| format!("{path}: {err}"))?;
        check(&text, &path, pack).map_err(|err| format!("{path}: {err}"))?;
    }
    Ok(())
}
