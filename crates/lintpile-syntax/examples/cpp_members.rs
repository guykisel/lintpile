//! A size check and an ownership check on the same four member calls.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Inventory;
use lintpile_syntax::{
    cpp_receivers,
    cpp_targets::{
        members::{Binding, Members},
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
        "class Pool { int slots; public: void reserve(int); void reserve(int) const{} };
        struct Hidden: Pool { void reserve(bool){} };
        struct Shown: Pool { using Pool::reserve; void reserve(bool){} };",
    );
    let pool = SupportLang::Cpp.ast_grep("void Pool::reserve(int n){ slots=n; }");
    let setup = SupportLang::Cpp.ast_grep(
        "void setup(Shown& s, Hidden& h, int n){
        auto copy=s; const auto& view=copy;
        copy.reserve(n); view.reserve(n); s.reserve(n); h.reserve(n); }",
    );
    let members = Members::new(BTreeMap::from([
        ("pool.hpp", Some(header.root())),
        ("pool.cpp", Some(pool.root())),
        ("setup.cpp", Some(setup.root())),
    ]))?;
    // In this closed example the only argument named n is the int parameter.
    let calls = members.resolve_sites("setup.cpp", |n| (n.text() == "n").then_some(Scalar::Int))?;
    assert_eq!(calls.inventory, Inventory::Complete);
    let mut results = Vec::new();
    for resolved in calls.sites {
        let object = resolved.site.call.receiver;
        let hit = resolved.binding?;
        let switch = size_became_switch(&hit);
        let copy = resizes_copy(&hit, object);
        println!(
            "{} -> {}:{:?} switch={switch} copy={copy}",
            hit.call.node.text(),
            hit.definition.unit,
            hit.definition.node.range()
        );
        results.push((switch, copy));
    }
    assert_eq!(
        results,
        [(false, true), (false, false), (false, false), (true, false)]
    );
    Ok(())
}
