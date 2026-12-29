//! A closed scripting SDK: trusted module IDs, single-name absolute imports,
//! plain no-argument stubs and a final call in the shipping frame script.
//! No loading, dynamic exports, builtin fallback or runtime identity claims.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    symbols::{resolve, Binding, Resolution, Scope},
    FileContext, Inventory, LintpileConfig, Location, Rule, RuleContext, RuleMetadata, Severity,
    Span, WorkspaceAnalysis,
};
use lintpile_syntax::{node_has_error, script::ScriptCall, SyntaxNode as Py};
use std::collections::BTreeMap;

type Namespace = Scope<String, String, String>;

fn site(file: &FileContext, node: &Py<'_>) -> Location {
    let r = node.range();
    file.location(Span::new(r.start, r.end))
}

fn name(node: &Py<'_>) -> Option<String> {
    let text = node.text();
    (matches!(node.kind().as_ref(), "identifier" | "dotted_name")
        && text.is_ascii()
        && !text.contains('.'))
    .then(|| text.into_owned())
}

fn exports(module: &str, file: &FileContext, statements: &[Py<'_>]) -> Option<Namespace> {
    let mut entries = Vec::new();
    for stmt in statements {
        match stmt.kind().as_ref() {
            "import_from_statement" => {
                let parts: Vec<_> = stmt.named_children().filter(|n| !n.is_extra()).collect();
                let [source, item] = parts.as_slice() else {
                    return None;
                };
                let scope = name(source)?;
                let (symbol, local) = if item.kind() == "aliased_import" {
                    (item.field("name")?, item.field("alias")?)
                } else {
                    (item.clone(), item.clone())
                };
                entries.push((
                    name(&local)?,
                    Binding::Import {
                        scope,
                        name: name(&symbol)?,
                    },
                    site(file, &local),
                ));
            }
            "function_definition" => {
                let id = stmt.field("name")?;
                let symbol = name(&id)?;
                if stmt.text() != format!("def {symbol}(): pass") {
                    return None;
                }
                let api = format!("{module}.{symbol}");
                entries.push((symbol, Binding::Declaration(api), site(file, &id)));
            }
            _ => return None,
        }
    }
    Some(Scope::new(Inventory::Complete, entries))
}

struct Call {
    target: String,
    at: Location,
    imports: Vec<Location>,
    declaration: Location,
}

fn inspect(files: &BTreeMap<&str, FileContext>) -> Option<Call> {
    let mut scopes = BTreeMap::new();
    let mut use_site = None;
    for (&module, file) in files {
        let tree = SupportLang::Python.ast_grep(file.text()?);
        let root = tree.root();
        if node_has_error(&root) {
            return None;
        }
        let mut statements: Vec<_> = root.named_children().filter(|n| !n.is_extra()).collect();
        if module == "frame" {
            let stmt = statements.pop()?;
            if stmt.kind() != "expression_statement" || stmt.children().len() != 1 {
                return None;
            }
            let call = ScriptCall::from_node(stmt.child(0)?)?;
            if call.node().field("arguments")?.text() != "()" {
                return None;
            }
            let callee = call.callee();
            use_site = Some((name(&callee)?, site(file, &callee)));
        }
        scopes.insert(module.to_owned(), exports(module, file, &statements)?);
    }
    let (symbol, at) = use_site?;
    let result = resolve(&scopes, &[String::from("frame")], &symbol);
    let Resolution::Found { declaration, site } = result.resolution else {
        return None;
    };
    Some(Call {
        target: declaration.clone(),
        at,
        imports: result.imports.into_iter().cloned().collect(),
        declaration: site.clone(),
    })
}

fn report(call: &Call, message: &str, out: &mut RuleContext<'_>) {
    let mut hit = out.report(call.at.clone(), message);
    for import in &call.imports {
        hit.related(import.clone(), "Imported here");
    }
    hit.related(call.declaration.clone(), "Declared here");
}

pub fn check(files: &BTreeMap<&str, FileContext>) -> WorkspaceAnalysis {
    let rules = [
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/load",
                "Load",
                "Avoid synchronous loads in the frame script",
                Severity::Warning,
            ),
            |call: &Call, out| {
                if call.target == "assets.load" {
                    report(call, "Blocking load in the frame script", out);
                }
            },
        ),
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/editor",
                "Editor",
                "Do not invoke editor commands in shipping",
                Severity::Error,
            ),
            |call: &Call, out| {
                if call.target == "editor.preview" {
                    report(call, "Editor command in a shipping script", out);
                }
            },
        ),
    ];
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &rules,
        &LintpileConfig::default(),
        || inspect(files),
        &mut result,
    );
    result
}

pub fn file(module: &str, source: &str) -> FileContext {
    let path = format!("{module}.py");
    FileContext::from_bytes(path.clone().into(), path.into(), source.as_bytes().to_vec())
}

#[cfg(not(test))]
fn main() {
    let files = BTreeMap::from([
        (
            "frame",
            file(
                "frame",
                "from tools import fetch as open_asset\nopen_asset()",
            ),
        ),
        ("tools", file("tools", "from assets import load as fetch")),
        ("assets", file("assets", "def load(): pass")),
    ]);
    for hit in check(&files).diagnostics {
        println!("{}: {}", hit.rule_id, hit.message);
    }
}
