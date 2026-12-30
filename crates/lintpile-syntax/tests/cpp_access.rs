use std::collections::BTreeMap;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Inventory::{Complete, Partial};
use lintpile_syntax::{
    cpp_receivers::{self, Qualification},
    cpp_targets::{
        literal,
        members::{Access, Members, Receiver},
        Gap,
    },
};

const CACHE: &str = "struct Cache {
    constexpr int read(){return 1;}
    constexpr int read() const{return 2;}
    bool ready() const{return true;}
};";

#[test]
fn qualification_and_storage_are_independent_at_each_use() {
    let source = "// λ\r\nvoid probe(Cache& source, const Cache& same){
        const auto& view = source;
        auto& alias = same;
        auto copy = same;
        source.read(); view.read(); same.read(); alias.read(); copy.read();
    }";
    let header = SupportLang::Cpp.ast_grep(CACHE);
    let tree = SupportLang::Cpp.ast_grep(source);
    let index = Members::new(BTreeMap::from([
        ("header", Some(header.root())),
        ("caller", Some(tree.root())),
    ]))
    .unwrap();
    let calls = index.resolve_sites("caller", literal).unwrap();
    assert_eq!(calls.inventory, Complete);
    let mut markers = String::new();
    let mut copied = Vec::new();
    let mut witnesses = Vec::new();
    for resolved in calls.sites {
        let hit = resolved.binding.unwrap();
        let object = resolved.site.call.receiver;
        assert_eq!(hit.call.unit, "caller");
        assert_eq!(hit.definition.unit, "header");
        assert_eq!(
            hit.receiver.text(),
            &source[object.binding.start..object.binding.end]
        );
        markers.push(
            match hit.definition.node.field("body").unwrap().text().as_ref() {
                "{return 1;}" => '1',
                "{return 2;}" => '2',
                _ => unreachable!(),
            },
        );
        copied.push(object.storage != object.parameter);
        witnesses.push(match object.qualification {
            Qualification::Const(at) => {
                assert_eq!(&source[at.start..at.end], "const");
                Some(at.start)
            }
            Qualification::Mutable => None,
            Qualification::Unknown => unreachable!(),
        });
    }
    assert_eq!(markers, "12221");
    assert_eq!(copied, [false, false, false, false, true]);
    let parameter = source.find("const Cache");
    assert_eq!(
        witnesses,
        [None, source.find("const auto"), parameter, parameter, None]
    );
}

#[test]
fn a_reference_can_inherit_const_from_a_copy_without_reverting_to_the_parameter() {
    let source = "void run(Cache original){
        auto const copy=original; auto& alias=(copy);
        { auto copy=alias; copy.read(); }
        if(alias.ready()){auto value=alias.read();}
        original.read();
    }";
    let header = SupportLang::Cpp.ast_grep(CACHE);
    let tree = SupportLang::Cpp.ast_grep(source);
    let index = Members::new(BTreeMap::from([
        ("h", Some(header.root())),
        ("q", Some(tree.root())),
    ]))
    .unwrap();
    let calls = index.resolve_sites("q", literal).unwrap();
    assert_eq!(calls.inventory, Complete);
    let [inner, outer, original] = calls.sites.as_slice() else {
        panic!()
    };
    assert_eq!(inner.binding.as_ref().unwrap().access, Access::Mutable);
    assert_eq!(outer.binding.as_ref().unwrap().access, Access::Const);
    assert_eq!(original.binding.as_ref().unwrap().access, Access::Mutable);
    assert_eq!(
        inner.site.call.receiver.storage.start,
        source.find("copy=alias").unwrap()
    );
    let receiver = outer.site.call.receiver;
    assert_eq!(
        receiver.storage.start,
        source.find("copy=original").unwrap()
    );
    assert_eq!(receiver.parameter, original.site.call.receiver.binding);
    assert!(outer.site.initializes.is_some());
    let guard = outer.site.guards[0].predicate;
    assert_eq!(guard.receiver, receiver);
    assert_eq!(
        Receiver::try_from(guard.receiver).unwrap().access,
        Access::Const
    );
}

#[test]
fn unknown_access_does_not_authorize_a_mutable_overload_or_erase_other_sites() {
    let source =
        "void run(Cache* const fixed, Cache const* frozen, volatile Cache& device, Cache& ok){
        fixed->read(); frozen->read(); auto& alias=device; alias.read(); ok.read();
    }";
    let tree = SupportLang::Cpp.ast_grep(source);
    let header = SupportLang::Cpp.ast_grep(CACHE);
    let index = Members::new(BTreeMap::from([
        ("h", Some(header.root())),
        ("q", Some(tree.root())),
    ]))
    .unwrap();
    assert_eq!(cpp_receivers::from_root(&tree.root()).inventory, Complete);
    let calls = index.resolve_sites("q", literal).unwrap();
    assert_eq!(calls.inventory, Partial);
    assert_eq!(calls.sites.len(), 4);
    for unresolved in &calls.sites[..3] {
        let receiver = unresolved.site.call.receiver;
        assert_eq!(receiver.qualification, Qualification::Unknown);
        assert_eq!(receiver.storage, receiver.parameter);
        assert!(matches!(unresolved.binding, Err(Gap::Unsupported)));
    }
    assert_eq!(
        calls.sites[3].binding.as_ref().unwrap().access,
        Access::Mutable
    );
    assert!(matches!(
        index.resolve_sites("other", literal),
        Err(Gap::IncompleteTarget)
    ));
}

#[test]
fn skipped_functions_and_failed_lookups_keep_later_calls_aligned() {
    let tree = SupportLang::Cpp.ast_grep(
        "void skip(Cache& x){while(x.ready()) x.read();}
        void mixed(Cache& x){x.read(); x.absent(); x.read();}",
    );
    let header = SupportLang::Cpp.ast_grep(CACHE);
    let index = Members::new(BTreeMap::from([
        ("h", Some(header.root())),
        ("q", Some(tree.root())),
    ]))
    .unwrap();
    let calls = index.resolve_sites("q", literal).unwrap();
    assert_eq!(calls.inventory, Partial);
    let [first, missing, last] = calls.sites.as_slice() else {
        panic!()
    };
    assert!(matches!(missing.binding, Err(Gap::NoViableDeclaration)));
    for selected in [first, last] {
        let hit = selected.binding.as_ref().unwrap();
        assert_eq!(hit.call.node.range().start, selected.site.call.span.start);
        assert_eq!(hit.call.node.text(), "x.read()");
    }
    assert!(first.site.call.span.start < last.site.call.span.start);
}

#[test]
fn a_skipped_body_cannot_certify_otherwise_successful_lookup() {
    let tree = SupportLang::Cpp.ast_grep(
        "void skip(Cache& x){while(x.ready()) x.read();}
        void ok(Cache const x){x.read();}",
    );
    let header = SupportLang::Cpp.ast_grep(CACHE);
    let index = Members::new(BTreeMap::from([
        ("h", Some(header.root())),
        ("q", Some(tree.root())),
    ]))
    .unwrap();
    let calls = index.resolve_sites("q", literal).unwrap();
    assert_eq!(calls.inventory, Partial);
    assert_eq!(calls.sites.len(), 1);
    assert_eq!(
        calls.sites[0].binding.as_ref().unwrap().access,
        Access::Const
    );
}
