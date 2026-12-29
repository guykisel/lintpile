#[path = "../examples/imported_symbols.rs"]
mod example;
use example::{check, file};
use lintpile_core::{
    FileContext,
    Inventory::{Complete, Partial},
};
use std::collections::BTreeMap;

fn modules() -> BTreeMap<&'static str, FileContext> {
    BTreeMap::from([
        ("assets", file("assets", "def load(): pass")),
        ("editor", file("editor", "def preview(): pass")),
        (
            "local",
            file("local", "def load(): pass\ndef preview(): pass"),
        ),
        (
            "frame",
            file(
                "frame",
                "# café\r\nfrom tools import action as perform\r\nperform()",
            ),
        ),
    ])
}

#[test]
fn changing_only_the_facade_changes_the_rule_not_the_use_site() {
    let mut files = modules();
    for (owner, symbol, rule) in [
        ("assets", "load", "studio/load"),
        ("editor", "preview", "studio/editor"),
    ] {
        files.insert(
            "tools",
            file("tools", &format!("from {owner} import {symbol} as action")),
        );
        let result = check(&files);
        assert_eq!(result.inventory, Complete);
        let [hit] = result.diagnostics.as_slice() else {
            panic!()
        };
        assert_eq!(hit.rule_id, rule);
        let locations: Vec<_> = std::iter::once(&hit.location)
            .chain(hit.related.iter().map(|r| &r.location))
            .collect();
        assert_eq!(locations.len(), 4);
        for (site, (module, text, line)) in locations.iter().zip([
            ("frame", "perform", 3),
            ("frame", "perform", 2),
            ("tools", "action", 1),
            (owner, symbol, 1),
        ]) {
            assert_eq!(site.path.as_str(), format!("{module}.py"));
            assert_eq!(files[module].snippet(site.span.unwrap()), Some(text));
            assert_eq!(site.line_col.unwrap().line, line);
        }
        files.insert(
            "tools",
            file("tools", &format!("from local import {symbol} as action")),
        );
        let quiet = check(&files);
        assert_eq!(quiet.inventory, Complete);
        assert_eq!(quiet.diagnostics.len(), 0);
    }
}

#[test]
fn direct_import_and_same_spelling_local_declaration() {
    let mut files = modules();
    files.insert("frame", file("frame", "from assets import load\nload()"));
    let direct = check(&files);
    assert_eq!(direct.diagnostics[0].rule_id, "studio/load");
    assert_eq!(direct.diagnostics[0].related.len(), 2);
    files.insert("frame", file("frame", "def load(): pass\nload()"));
    let local = check(&files);
    assert_eq!(local.inventory, Complete);
    assert_eq!(local.diagnostics.len(), 0);
}

#[test]
fn unknown_and_conflicting_imports_cannot_select_a_candidate() {
    let mut files = modules();
    for source in [
        "from absent import load as action",
        "from tools import action",
        "from assets import missing as action",
        "from assets import *",
        "from assets import load as action\nfrom editor import preview as action",
        "from assets import load as action\naction = custom",
        "from .assets import load as action",
        "from assets import (",
    ] {
        files.insert("tools", file("tools", source));
        let result = check(&files);
        assert_eq!(result.inventory, Partial, "{source}");
        assert_eq!(result.diagnostics.len(), 0, "{source}");
    }
}
