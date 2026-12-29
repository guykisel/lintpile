//! Two synthetic API contracts. The first predicate is a stable Boolean
//! throughout the branch; the writer mutates only its receiver's own buffer.
//! Neither contract follows from the spelling of a method in arbitrary C++.

use lintpile_core::Span;
use lintpile_unreal::cpp::receivers::{Passing, Site};

/// A dependency declaration while this particular context is not collecting.
pub fn ignored_dependency(site: &Site<'_>) -> Option<Span> {
    let action = site.call;
    let context = action.receiver;
    if context.type_name != "SaveContext"
        || context.passing != Passing::Pointer
        || action.method != "AddDependency"
        || action.argument.is_none()
    {
        return None;
    }
    site.guards.iter().find_map(|guard| {
        let test = guard.predicate;
        (!guard.result
            && test.method == "IsCollecting"
            && test.argument.is_none()
            && test.receiver.storage == context.storage)
            .then_some(test.span)
    })
}

/// A write to a local snapshot rather than the caller's output object.
/// Doesn't rule out a later merge or claim a lost update.
pub fn snapshot_write(site: &Site<'_>) -> Option<Span> {
    let writer = site.call.receiver;
    (writer.type_name == "Writer"
        && writer.passing == Passing::Reference
        && writer.storage != writer.parameter
        && site.call.method == "Append"
        && site.call.argument.is_none())
    .then_some(writer.storage)
}

#[cfg(not(test))]
fn main() {
    let source = "void save(SaveContext* c, Input i, Writer& output) {
        if (c->IsCollecting()) return;
        auto alias = c;
        alias->AddDependency(i);
        auto draft = output;
        auto& sink = draft;
        sink.Append();
    }";
    let text = |s: Span| &source[s.start..s.end];
    let facts = lintpile_unreal::cpp::receivers::collect(source);
    println!("Inventory: {:?}", facts.inventory);
    for site in facts.sites {
        let action = text(site.call.span);
        if let Some(at) = ignored_dependency(&site) {
            println!("{action}: {} was false", text(at));
        }
        if let Some(at) = snapshot_write(&site) {
            println!("{action}: writes to local copy {}", text(at));
        }
    }
}
