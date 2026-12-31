//! One Python syntax tree, queried at a particular identifier use. A declaration
//! is not a claim about the value reaching the use (or about object identity).
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::SyntaxNode as Py;
use ast_grep_language::SupportLang;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone)]
pub enum Binding<'a> {
    Import(Py<'a>),
    Assignment(Py<'a>),
    Parameter(Py<'a>),
    LoopTarget(Py<'a>),
    /// Lookup reached the module without a declaration. May be a builtin.
    NotFound,
    /// Unsupported region, conflicting declarations or a possible write.
    Unknown,
}

// Preserve declaration identity for direct calls without changing the
// conservative public Binding::Unknown result for function names.
#[derive(Clone)]
enum Declaration<'a> {
    Function(Py<'a>),
    Other(Binding<'a>),
}

/// Declaration evidence for a single Python module.
pub struct Bindings<'a> {
    root: Py<'a>,
    redirected: HashSet<String>,
    scopes: HashMap<usize, HashMap<String, Declaration<'a>>>,
}

pub(crate) fn name<'a>(id: &'a Py<'_>) -> Cow<'a, str> {
    let text = id.text();
    if text.is_ascii() {
        text
    } else {
        Cow::Owned(text.nfkc().collect())
    }
}

fn comprehension(node: &Py<'_>) -> bool {
    matches!(
        node.kind().as_ref(),
        "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
    )
}

fn scope(node: &Py<'_>) -> bool {
    comprehension(node)
        || matches!(
            node.kind().as_ref(),
            "module" | "function_definition" | "class_definition" | "lambda"
        )
}

pub fn field_is(parent: &Py<'_>, field: &str, node: &Py<'_>) -> bool {
    parent
        .field(field)
        .is_some_and(|n| n.node_id() == node.node_id())
}

// The first iterable belongs to the enclosing region. Apply this exception
// independently at every level, including comprehensions inside iterables.
fn first_iterable_contains(owner: &Py<'_>, id: &Py<'_>) -> Option<bool> {
    let first = owner.children().find(|n| n.kind() == "for_in_clause")?;
    Some(first.field("right")?.range().contains(&id.range().start))
}

// Only direct syntax: don't infer the identity of escaped mapping objects.
fn namespace_write(call: &Py<'_>) -> bool {
    let Some(access) = call.parent() else {
        return false;
    };
    match access.kind().as_ref() {
        "subscript" => access
            .parent()
            .is_some_and(|p| p.kind() == "delete_statement" || field_is(&p, "left", &access)),
        "attribute"
            if access
                .parent()
                .is_some_and(|p| p.kind() == "call" && field_is(&p, "function", &access)) =>
        {
            access.field("attribute").is_some_and(|attr| {
                matches!(
                    attr.text().as_ref(),
                    "update"
                        | "clear"
                        | "pop"
                        | "popitem"
                        | "setdefault"
                        | "__setitem__"
                        | "__delitem__"
                )
            })
        }
        _ => false,
    }
}

impl<'a> Bindings<'a> {
    /// Return no index for an unsupported or incomplete module.
    pub fn collect(root: &Py<'a>) -> Option<Self> {
        if *root.lang() != SupportLang::Python || root.kind() != "module" {
            return None;
        }
        let mut result = Self {
            root: root.clone(),
            redirected: HashSet::new(),
            scopes: HashMap::new(),
        };
        for node in root.dfs() {
            if node.is_error() || node.is_missing() || node.kind() == "wildcard_import" {
                return None;
            }
            if node.kind() == "identifier" {
                result.record(&node)?;
            }
        }
        Some(result)
    }

    fn record(&mut self, node: &Py<'a>) -> Option<()> {
        // Grouping a receiver, as in (controls).press(...), must not
        // turn the use into a possible declaration.
        let parent = node
            .ancestors()
            .find(|p| p.kind() != "parenthesized_expression")?;
        // Ignore definite reads. An unclassified occurrence may bind the name.
        let binding = match parent.kind().as_ref() {
            // These can install names without a declaration. Reading a
            // namespace alone (e.g. logging locals()) isn't a write.
            "call" if name(node) == "exec" => return None,
            "call"
                if matches!(name(node).as_ref(), "globals" | "locals")
                    && namespace_write(&parent) =>
            {
                return None
            }
            "call" | "attribute" => return Some(()),
            "dotted_name" => {
                let stmt = parent.parent()?;
                if stmt.kind() == "aliased_import" || field_is(&stmt, "module_name", &parent) {
                    return Some(());
                }
                if matches!(
                    stmt.kind().as_ref(),
                    "import_statement" | "import_from_statement"
                ) && parent.text() == node.text()
                {
                    Binding::Import(node.clone())
                } else {
                    Binding::Unknown
                }
            }
            "aliased_import" => Binding::Import(node.clone()),
            "assignment" if field_is(&parent, "right", node) => return Some(()),
            "assignment" if field_is(&parent, "left", node) => Binding::Assignment(node.clone()),
            "parameters" | "typed_parameter" => Binding::Parameter(node.clone()),
            "default_parameter" | "typed_default_parameter" if field_is(&parent, "name", node) => {
                Binding::Parameter(node.clone())
            }
            "for_in_clause" if field_is(&parent, "left", node) => Binding::LoopTarget(node.clone()),
            "global_statement" | "nonlocal_statement" => {
                self.redirected.insert(name(node).into_owned());
                return Some(());
            }
            _ => Binding::Unknown,
        };
        // A walrus in a comprehension may write to the containing scope
        // (PEP 572). Do not assume the iterable was nonempty.
        let walrus = parent.kind() == "named_expression" && field_is(&parent, "name", node);
        let owner = node
            .ancestors()
            .filter(scope)
            .find(|n| !walrus || !comprehension(n))?;
        // A write in a default argument is evaluated outside the function.
        // Avoid attributing it to the body or trusting the outer declaration.
        if walrus
            && matches!(owner.kind().as_ref(), "function_definition" | "lambda")
            && !owner.field("body")?.range().contains(&node.range().start)
        {
            self.redirected.insert(name(node).into_owned());
            return Some(());
        }
        let owner = if matches!(
            owner.kind().as_ref(),
            "function_definition" | "class_definition"
        ) && field_is(&owner, "name", node)
        {
            owner.ancestors().find(scope)?
        } else {
            owner
        };
        let declaration =
            if parent.kind() == "function_definition" && field_is(&parent, "name", node) {
                Declaration::Function(parent)
            } else {
                Declaration::Other(binding)
            };
        self.scopes
            .entry(owner.node_id())
            .or_default()
            .entry(name(node).into_owned())
            .and_modify(|old| *old = Declaration::Other(Binding::Unknown))
            .or_insert(declaration);
        Some(())
    }

    /// Query an identifier in this tree. Foreign trees and ambiguous uses yield unknown.
    pub fn lookup(&self, id: &Py<'a>) -> Binding<'a> {
        match self.declaration(id) {
            Some(Declaration::Other(binding)) => binding,
            Some(Declaration::Function(_)) | None => Binding::Unknown,
        }
    }

    /// Unique undecorated module definition, not proof of runtime dispatch.
    pub fn module_function(&self, id: &Py<'a>) -> Option<Py<'a>> {
        let Declaration::Function(def) = self.declaration(id)? else {
            return None;
        };
        (def.parent()?.kind() == "module").then_some(def)
    }

    fn declaration(&self, id: &Py<'a>) -> Option<Declaration<'a>> {
        if id.kind() != "identifier" || !std::ptr::eq(self.root.get_doc(), id.get_doc()) {
            return None;
        }
        let key = name(id);
        if self.redirected.contains(key.as_ref()) {
            return None;
        }
        for owner in id.ancestors().filter(scope) {
            match owner.kind().as_ref() {
                "class_definition" | "lambda" => return None,
                "function_definition"
                    if owner
                        .field("body")
                        .is_none_or(|body| !body.range().contains(&id.range().start)) =>
                {
                    return None
                }
                _ if comprehension(&owner) => match first_iterable_contains(&owner, id) {
                    Some(true) => continue,
                    Some(false) => {}
                    None => return None,
                },
                _ => {}
            }
            if let Some(binding) = self
                .scopes
                .get(&owner.node_id())
                .and_then(|names| names.get(key.as_ref()))
            {
                return Some(binding.clone());
            }
        }
        Some(Declaration::Other(Binding::NotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ast_grep_language::LanguageExt;

    #[test]
    fn module_calls_use_the_same_shadowing_rules_without_changing_lookup() {
        let source = "def load(): pass\ndef export(): load()\ndef shadow(load): load()";
        let tree = SupportLang::Python.ast_grep(source);
        let bindings = Bindings::collect(&tree.root()).unwrap();
        let root = tree.root();
        let mut calls = root
            .dfs()
            .filter(|n| n.kind() == "call")
            .map(|n| n.field("function").unwrap());
        let direct = calls.next().unwrap();
        let shadow = calls.next().unwrap();
        assert!(matches!(bindings.lookup(&direct), Binding::Unknown));
        assert_eq!(bindings.module_function(&direct).unwrap().range().start, 0);
        assert!(matches!(bindings.lookup(&shadow), Binding::Parameter(_)));
        assert!(bindings.module_function(&shadow).is_none());
    }

    #[test]
    fn each_first_iterable_escapes_exactly_its_own_region() {
        let source = "# café\r\nfrom pdb import set_trace as stop\r\n\
            [[stop() for stop in (stop(),)] for stop in (stop(),)]\r\nstop()";
        let tree = SupportLang::Python.ast_grep(source);
        let names = Bindings::collect(&tree.root()).unwrap();
        let uses: Vec<_> = tree
            .root()
            .dfs()
            .filter(|n| n.kind() == "call")
            .map(|n| n.field("function").unwrap())
            .collect();
        let ids: Vec<_> = source
            .match_indices("stop")
            .map(|(at, _)| at..at + 4)
            .collect();
        assert_eq!(uses.len(), 4);
        for (call, (use_index, declaration)) in uses.iter().zip([(1, 2), (3, 4), (5, 0), (6, 0)]) {
            assert_eq!(call.range(), ids[use_index]);
            let binding = names.lookup(call);
            let site = match binding {
                Binding::LoopTarget(n) if declaration != 0 => n,
                Binding::Import(n) if declaration == 0 => n,
                Binding::Import(_)
                | Binding::Assignment(_)
                | Binding::Parameter(_)
                | Binding::LoopTarget(_)
                | Binding::NotFound
                | Binding::Unknown => panic!("wrong binding for {use_index}"),
            };
            assert_eq!(site.range(), ids[declaration]);
        }
    }

    #[test]
    fn distinguish_absence_from_unavailable_or_conflicting_evidence() {
        let lang = SupportLang::Python;
        for source in [
            "from module import *\nstop()",
            "stop()\nif :",
            "exec(code)\nstop()",
            "globals()[key] = fake\nstop()",
            "globals().update(data)\nstop()",
        ] {
            assert!(Bindings::collect(&lang.ast_grep(source).root()).is_none());
        }
        for source in [
            "def f(stop):\n    stop()\n    stop = other",
            "stop = first\nstop = second\nstop()",
            "class C:\n    stop()",
            "def f():\n    global stop\n    stop()",
            "[(stop := other) for x in ()]\nstop()",
            "def f(x=(stop := other)): pass\nstop()",
            "def f(arg=stop()): pass",
            "lambda stop: stop()",
        ] {
            let tree = lang.ast_grep(source);
            let names = Bindings::collect(&tree.root()).unwrap();
            let id = tree
                .root()
                .dfs()
                .find(|n| n.kind() == "call")
                .unwrap()
                .field("function")
                .unwrap();
            assert!(matches!(names.lookup(&id), Binding::Unknown), "{source}");
        }
        let tree = lang.ast_grep("stop()");
        let id = tree
            .root()
            .dfs()
            .find(|n| n.kind() == "identifier")
            .unwrap();
        let other = lang.ast_grep("stop()");
        assert!(matches!(
            Bindings::collect(&tree.root()).unwrap().lookup(&id),
            Binding::NotFound
        ));
        assert!(matches!(
            Bindings::collect(&other.root()).unwrap().lookup(&id),
            Binding::Unknown
        ));
    }
}
