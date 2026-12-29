//! Synthetic C++ contract: one leaf helper and one caller. State owns its
//! scalar tint. Save takes a snapshot; Reset writes white at destruction.
//! Target owns allocation 7; the explicit take/drop calls concern allocation 8.
//! All operations are nonthrowing. No macros, overloading or hidden effects.

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    effects::{self, Origin, Passing, Step, Summary},
    exits::{
        self,
        Effect::{Acquire, Release, Set},
        Operand::{self, Load, Value},
    },
    Inventory,
};
use lintpile_syntax::{
    cpp_flow::{self, Actions, Contracts, Flow, Site},
    cpp_receivers as cpp, SyntaxNode,
};
use std::collections::BTreeMap;

pub type Graph = Flow<&'static str, usize, u8>;
pub type Completion = exits::Exit<&'static str, usize, u8, Site>;
const TINT: usize = 0;
const BLUE: u8 = 1;

struct Drawing {
    writes_caller: bool,
}

// Resolve one non-branching helper. A write to a value parameter is real
// inside paint, but not a replacement of the caller's tint.
fn helper(node: &SyntaxNode<'_>) -> Option<Drawing> {
    if node.field("type")?.text() != "void" || node.dfs().any(|n| n.kind() == "if_statement") {
        return None;
    }
    let def = cpp::definition(node)?;
    let [param] = def.parameters.as_slice() else {
        return None;
    };
    let cpp::Body::Members(sites) = def.body else {
        return None;
    };
    let [site] = sites.as_slice() else {
        return None;
    };
    if def.name != "paint"
        || param.type_name != "State"
        || site.call.receiver.storage != param.parameter
        || site.call.method != "Red"
        || site.call.argument.is_some()
        || site.initializes.is_some()
    {
        return None;
    }
    let passing = match param.passing {
        cpp::Passing::Reference => Passing::Shared,
        cpp::Passing::Value => Passing::Snapshot,
        cpp::Passing::Pointer => return None,
    };
    let summary: Summary<_, _, (), _> = Summary {
        parameters: vec![("x", passing)],
        body: vec![(Step::Write { to: "x" }, site.call.span)],
        returns: None,
        inventory: Inventory::Complete,
    };
    let functions = BTreeMap::from([("paint", summary)]);
    let trace = effects::apply(&functions, &"paint", &["s"], 3).ok()?;
    Some(Drawing {
        writes_caller: matches!(trace.output(&"s")?, Origin::Event(_)),
    })
}

impl Contracts<'_, &'static str, usize, u8> for Drawing {
    fn condition(&self, value: &SyntaxNode<'_>) -> Option<(&'static str, bool)> {
        let text = value.text();
        let name = text.strip_prefix('!').unwrap_or(&text);
        let flag = ["early", "draw", "keep"].into_iter().find(|s| *s == name)?;
        Some((flag, name == text))
    }
    fn actions(&self, stmt: &SyntaxNode<'_>) -> Option<Actions<usize, u8>> {
        let (now, cleanup) = match stmt.text().as_ref() {
            "Save outer{s};" | "Save inner{s};" => {
                // Use the declaration, not the spelling: an inner scope may shadow it.
                let slot = stmt.range().start + 1;
                (
                    vec![Set {
                        to: slot,
                        from: Load(TINT),
                    }],
                    vec![Set {
                        to: TINT,
                        from: Load(slot),
                    }],
                )
            }
            "Reset reset{s};" => (
                vec![],
                vec![Set {
                    to: TINT,
                    from: Value(3),
                }],
            ),
            "Target target{s};" => (vec![Acquire(7)], vec![Release(Value(7))]),
            "take(s);" => (vec![Acquire(8)], vec![]),
            "drop(s);" => (vec![Release(Value(8))], vec![]),
            "paint(s);" if self.writes_caller => (
                vec![Set {
                    to: TINT,
                    from: Value(2),
                }],
                vec![],
            ),
            "paint(s);" => (vec![], vec![]),
            _ => return None,
        };
        Some(Actions { now, cleanup })
    }
    fn result(&self, expression: &SyntaxNode<'_>) -> Option<Operand<usize, u8>> {
        match expression.text().as_ref() {
            "s.tint" => Some(Load(TINT)),
            "0" => Some(Value(0)),
            _ => None,
        }
    }
}

/// Fixed caller signature and unique declarations for the synthetic API.
pub fn graph(source: &str) -> Option<Graph> {
    let tree = SupportLang::Cpp.ast_grep(source);
    let root = tree.root();
    if root.get_inner_node().has_error() {
        return None;
    }
    let mut functions = root.named_children().filter(|n| !n.is_extra());
    let model = helper(&functions.next()?)?;
    let caller = functions.next()?;
    if functions.next().is_some()
        || caller.field("declarator")?.text()
            != "drawOne(State& s, bool early, bool draw, bool keep)"
    {
        return None;
    }
    cpp_flow::lower(&caller, &model)
}

pub fn paths(graph: &Graph) -> exits::Report<&'static str, usize, u8, Site> {
    exits::analyze(
        &graph.nodes,
        graph.entry,
        &BTreeMap::from([(TINT, BLUE)]),
        4096,
    )
}

pub fn changed(exit: &Completion) -> Option<Site> {
    let &(value, at) = exit.value(&TINT)?;
    if value == BLUE {
        None
    } else {
        at
    }
}

// No ownership transfer via the scalar result under this API.
pub fn outstanding(exit: &Completion) -> Vec<(u8, Site)> {
    exit.handles
        .iter()
        .filter(|(_, life)| life.released.is_none())
        .map(|(&id, life)| (id, life.acquired))
        .collect()
}

#[allow(dead_code)]
fn main() -> Result<(), &'static str> {
    let source = "void paint(State& x) { x.Red(); }
int drawOne(State& s, bool early, bool draw, bool keep) {
    if (early) return 0;
    Target target{s};
    if (draw) take(s);
    Save outer{s};
    paint(s);
    if (keep) return s.tint;
    if (draw) drop(s);
    return 0;
}";
    let graph = graph(source).ok_or("unsupported function")?;
    let report = paths(&graph);
    if report.first_gap.is_some() {
        return Err("incomplete analysis");
    }
    for exit in report.exits {
        let branches: Vec<_> = graph
            .decisions(&exit)
            .map(|(span, result)| (&source[span.start..span.end], result))
            .collect();
        println!(
            "{branches:?}: {:?}, tint changed={}, outstanding={:?}",
            exit.outcome,
            changed(&exit).is_some(),
            outstanding(&exit)
        );
    }
    Ok(())
}
