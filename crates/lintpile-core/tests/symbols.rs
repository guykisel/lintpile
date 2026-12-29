use lintpile_core::{
    symbols::{
        resolve,
        Binding::{self, Declaration, Import},
        Resolution, Scope,
    },
    Inventory::{Complete, Partial},
    Location,
};
use std::collections::BTreeMap;

type Table = Scope<u16, u16, u16>;
fn scope(rows: impl IntoIterator<Item = (u16, Binding<u16, u16, u16>, &'static str)>) -> Table {
    Scope::new(
        Complete,
        rows.into_iter().map(|(n, b, p)| (n, b, Location::file(p))),
    )
}

#[test]
fn only_complete_absence_allows_lexical_fallback() {
    let mut scopes = BTreeMap::from([(1, scope([])), (2, scope([(7, Declaration(70), "outer")]))]);
    let query = |tables: &BTreeMap<_, Table>| {
        matches!(
            resolve(tables, &[1, 2], &7).resolution,
            Resolution::Found {
                declaration: 70,
                ..
            }
        )
    };
    assert!(query(&scopes));
    scopes.insert(1, scope([(7, Declaration(71), "inner")]));
    let local = resolve(&scopes, &[1, 2], &7);
    assert_eq!(
        local.resolution,
        Resolution::Found {
            declaration: &71,
            site: &Location::file("inner")
        }
    );
    assert_eq!(local.imports.len(), 0);
    scopes.insert(
        1,
        Scope::new(Partial, [(7, Declaration(70), Location::file("possible"))]),
    );
    assert_eq!(
        resolve(&scopes, &[1, 2], &7).resolution,
        Resolution::Unknown
    );
    scopes.remove(&1);
    assert_eq!(
        resolve(&scopes, &[1, 2], &7).resolution,
        Resolution::Unknown
    );
    assert_eq!(resolve(&scopes, &[], &7).resolution, Resolution::Unknown);
    assert_eq!(resolve(&scopes, &[2], &9).resolution, Resolution::Missing);
}

#[test]
fn imported_names_do_not_fall_back_to_the_caller() {
    let mut scopes = BTreeMap::from([
        (1, scope([(7, Import { scope: 3, name: 8 }, "alias")])),
        (
            2,
            scope([(7, Declaration(7), "local"), (8, Declaration(8), "nearby")]),
        ),
    ]);
    assert_eq!(
        resolve(&scopes, &[1, 2], &7).resolution,
        Resolution::Unknown
    );
    scopes.insert(3, scope([]));
    let missing = resolve(&scopes, &[1, 2], &7);
    assert_eq!(missing.resolution, Resolution::Missing);
    assert_eq!(missing.imports, [&Location::file("alias")]);
    scopes.insert(
        3,
        scope([(8, Declaration(8), "a"), (8, Declaration(9), "b")]),
    );
    let conflict = resolve(&scopes, &[1, 2], &7);
    assert_eq!(
        conflict.resolution,
        Resolution::Conflict(vec![&Location::file("a"), &Location::file("b")])
    );
    assert_eq!(conflict.imports, [&Location::file("alias")]);
}

#[test]
fn cycle_identity_includes_both_scope_and_name() {
    let mut scopes = BTreeMap::from([
        (
            1,
            scope([
                (1, Import { scope: 2, name: 1 }, "first"),
                (2, Import { scope: 1, name: 1 }, "back"),
            ]),
        ),
        (2, scope([(1, Import { scope: 1, name: 2 }, "second")])),
    ]);
    let cycle = resolve(&scopes, &[1], &1);
    assert_eq!(cycle.resolution, Resolution::Cycle);
    assert_eq!(
        cycle.imports,
        [
            &Location::file("first"),
            &Location::file("second"),
            &Location::file("back")
        ]
    );
    scopes.insert(
        1,
        scope([
            (1, Import { scope: 2, name: 1 }, "first"),
            (2, Declaration(90), "api"),
        ]),
    );
    assert_eq!(
        resolve(&scopes, &[1], &1).resolution,
        Resolution::Found {
            declaration: &90,
            site: &Location::file("api")
        }
    );
}
