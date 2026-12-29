//! A size check and an ownership check on the same three member calls.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Inventory;
use lintpile_syntax::{
    cpp_receivers,
    cpp_targets::{
        members::{Access, Binding, Members, Receiver},
        Gap, Scalar,
    },
};
use std::collections::BTreeMap;

fn size_became_switch(hit: &Binding<'_>) -> bool {
    hit.arguments
        .iter()
        .any(|arg| arg.from == Scalar::Int && arg.to == Scalar::Bool)
}

// This fixture's API contract: the sole definition in pool.cpp resizes
// independent per-object storage. Neither constness nor spelling proves that.
fn resizes_copy(hit: &Binding<'_>, object: cpp_receivers::Receiver<'_>) -> bool {
    hit.definition.unit == "pool.cpp" && object.storage != object.parameter
}

fn main() -> Result<(), Gap> {
    let header = SupportLang::Cpp.ast_grep(
        "class Pool { int slots; public: void reserve(int); };
        struct Hidden: Pool { void reserve(bool){} };
        struct Shown: Pool { using Pool::reserve; void reserve(bool){} };",
    );
    let pool = SupportLang::Cpp.ast_grep("void Pool::reserve(int n){ slots=n; }");
    let setup = SupportLang::Cpp.ast_grep(
        "void setup(Shown& s, Hidden& h, int n){
        auto copy=s; copy.reserve(n); s.reserve(n); h.reserve(n); }",
    );
    let members = Members::new(BTreeMap::from([
        ("pool.hpp", Some(header.root())),
        ("pool.cpp", Some(pool.root())),
        ("setup.cpp", Some(setup.root())),
    ]))?;
    let calls = cpp_receivers::from_root(&setup.root());
    assert_eq!(calls.inventory, Inventory::Complete);
    let mut results = Vec::new();
    for call in setup.root().dfs().filter(|n| n.kind() == "call_expression") {
        let site = calls
            .sites
            .iter()
            .find(|s| {
                s.call.span.start == call.range().start && s.call.span.end == call.range().end
            })
            .ok_or(Gap::Unsupported)?;
        let object = site.call.receiver;
        // In this closed example all three receivers are mutable lvalues,
        // and the only use of n in an argument names the int parameter.
        let receiver = Receiver {
            class: object.type_name,
            access: Access::Mutable,
        };
        let hit = members.resolve("setup.cpp", &call, receiver, |n| {
            (n.text() == "n").then_some(Scalar::Int)
        })?;
        let switch = size_became_switch(&hit);
        let copy = resizes_copy(&hit, object);
        println!(
            "{} -> {}:{:?} switch={switch} copy={copy}",
            call.text(),
            hit.definition.unit,
            hit.definition.node.range()
        );
        results.push((switch, copy));
    }
    assert_eq!(results, [(false, true), (false, false), (true, false)]);
    Ok(())
}
