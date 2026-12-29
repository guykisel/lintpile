//! Two questions about the same call. Did the size become a Boolean flag?
//! Can the selected helper finish with the temporary target still live?

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::exits::{self, Effect, Operand};
use lintpile_syntax::{
    cpp_flow::{self, Actions, Contracts},
    cpp_targets::{literal, Binding, Gap, Scalar, Target},
    SyntaxNode,
};
use std::collections::BTreeMap;

fn size_became_flag(binding: &Binding<'_>) -> bool {
    binding
        .arguments
        .iter()
        .any(|a| a.from == Scalar::Int && a.to == Scalar::Bool)
}

// In these synthetic helpers only, acquire and release concern one fresh
// allocation and cannot throw. Don't infer this from arbitrary API spellings.
struct Temporary;
impl Contracts<'_, (), (), u8> for Temporary {
    fn condition(&self, _: &SyntaxNode<'_>) -> Option<((), bool)> {
        None
    }
    fn actions(&self, statement: &SyntaxNode<'_>) -> Option<Actions<(), u8>> {
        let action = match statement.text().as_ref() {
            "acquire();" => Effect::Acquire(7),
            "release();" => Effect::Release(Operand::Value(7)),
            _ => return None,
        };
        Some(Actions {
            now: vec![action],
            cleanup: vec![],
        })
    }
    fn result(&self, _: &SyntaxNode<'_>) -> Option<Operand<(), u8>> {
        None
    }
}

fn leaves_live(binding: &Binding<'_>) -> Option<bool> {
    let flow = cpp_flow::lower(&binding.definition.node, &Temporary)?;
    let report = exits::analyze(&flow.nodes, flow.entry, &BTreeMap::new(), 64);
    if report
        .exits
        .iter()
        .any(|exit| exit.handles.values().any(|h| h.released.is_none()))
    {
        Some(true)
    } else {
        report.first_gap.is_none().then_some(false)
    }
}

fn main() -> Result<(), Gap> {
    let api = SupportLang::Cpp.ast_grep(
        "void reserve(bool); void small(){::reserve(64);}
        void reserve(int); void large(){::reserve(64);}",
    );
    let helpers = SupportLang::Cpp.ast_grep(
        "void acquire(); void release();
        void reserve(int){ acquire(); } void reserve(bool){ acquire(); release(); }",
    );
    let target = Target::new(BTreeMap::from([
        ("calls.cpp", Some(api.root())),
        ("pool.cpp", Some(helpers.root())),
    ]))?;
    let mut outcomes = Vec::new();
    for call in api.root().dfs().filter(|n| n.kind() == "call_expression") {
        let binding = target.resolve("calls.cpp", &call, literal)?;
        let flags = (size_became_flag(&binding), leaves_live(&binding));
        println!(
            "{}:{:?} -> {}:{} flag={} live={:?}",
            binding.call.unit,
            call.range(),
            binding.definition.unit,
            binding
                .definition
                .node
                .field("declarator")
                .ok_or(Gap::Unsupported)?
                .text(),
            flags.0,
            flags.1
        );
        outcomes.push(flags);
    }
    assert_eq!(outcomes, [(true, Some(false)), (false, Some(true))]);
    Ok(())
}
