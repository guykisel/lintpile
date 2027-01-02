//! Compare two trusted, loose project Content trees. See docs/architecture-checks.md.
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::graph::{ConditionalGraph, Edge, Guard};
use lintpile_core::{Inventory, Location};
use lintpile_unreal::uasset::parse_uasset_header;
use serde::Serialize;

use support::{Result, View};

type Imports<'a> = BTreeSet<(&'a str, &'a str)>;
type Tree = BTreeMap<String, String>;

#[derive(Clone)]
struct Package {
    path: Utf8PathBuf,
    imports: BTreeSet<String>,
}

type Snapshot = BTreeMap<String, Package>;

fn read_snapshot(root: &Utf8Path, view: View, limit: usize) -> Result<Snapshot> {
    let mut packages = Snapshot::new();
    support::visit(root, view, limit, |name, relative, bytes| {
        let path = root.join(relative);
        let imports = match view {
            View::Soft => lintpile_unreal::uasset::soft_package_references(bytes)
                .map_err(|gap| format!("{gap:?} soft package table: {path:?}"))?,
            View::Imports => {
                let header = parse_uasset_header(bytes).map_err(|e| format!("{path:?}: {e}"))?;
                if !header.import_table_complete {
                    return Err(format!("incomplete import table: {path:?}").into());
                }
                header.imported_packages
            }
        };
        packages.insert(
            name,
            Package {
                path: relative.to_owned(),
                imports,
            },
        );
        Ok(())
    })?;
    Ok(packages)
}

fn imports(snapshot: &Snapshot) -> Imports<'_> {
    snapshot
        .iter()
        .flat_map(|(name, package)| {
            package
                .imports
                .iter()
                .filter(move |target| target.starts_with("/Game/") && *target != name)
                .map(move |target| (name.as_str(), target.as_str()))
        })
        .collect()
}

#[derive(Serialize)]
struct Impact<'a> {
    package_count: usize,
    unresolved: BTreeSet<&'a str>,
    dependency_parent: Tree,
    referencer_next: Tree,
    referring_maps: BTreeSet<String>,
}

fn impact<'a>(snapshot: &Snapshot, imports: &Imports<'a>, root: &str, changed: &str) -> Impact<'a> {
    // Missing exact targets are terminal observations, never proof of a broken link.
    let unresolved = imports
        .iter()
        .filter_map(|&(_, to)| (!snapshot.contains_key(to)).then_some(to))
        .collect();
    let edges = imports.iter().map(|&(from, to)| Edge {
        from,
        to,
        kind: (),
        guard: Guard::Always,
        site: Location::file(snapshot[from].path.clone()),
    });
    let graph = ConditionalGraph::new(Inventory::Partial, edges);
    let dependency_parent = graph
        .paths_from(&root, &(), |()| true)
        .tree_edges()
        .filter(|edge| edge.to != root)
        .map(|edge| (edge.to.to_owned(), edge.from.to_owned()))
        .collect();
    let referencer_next: Tree = graph
        .paths_to(&changed, &(), |()| true)
        .tree_edges()
        .filter(|edge| edge.from != changed)
        .map(|edge| (edge.from.to_owned(), edge.to.to_owned()))
        .collect();
    let referring_maps = referencer_next
        .keys()
        .filter(|name| {
            snapshot[*name]
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("umap"))
        })
        .cloned()
        .collect();
    Impact {
        package_count: snapshot.len(),
        unresolved,
        dependency_parent,
        referencer_next,
        referring_maps,
    }
}

#[derive(Serialize)]
#[serde(tag = "evidence")]
enum Changes<'a> {
    #[serde(rename = "observed /Game/ header imports only; not verified hard dependencies")]
    Imports {
        added_imports: Imports<'a>,
        removed_imports: Imports<'a>,
    },
    #[serde(rename = "soft_package_references")]
    Soft {
        added_soft: Imports<'a>,
        removed_soft: Imports<'a>,
    },
}

#[derive(Serialize)]
struct Comparison<'a> {
    #[serde(flatten)]
    changes: Changes<'a>,
    root: &'a str,
    changed: &'a str,
    newly_reachable: Vec<String>,
    no_longer_reachable: Vec<String>,
    base: Impact<'a>,
    head: Impact<'a>,
}

fn difference(left: &Tree, right: &Tree) -> Vec<String> {
    left.keys()
        .filter(|key| !right.contains_key(*key))
        .cloned()
        .collect()
}

fn compare<'a>(
    view: View,
    base: &'a Snapshot,
    head: &'a Snapshot,
    root: &'a str,
    changed: &'a str,
) -> Result<Comparison<'a>> {
    if !base.contains_key(root) || !head.contains_key(root) {
        return Err("expected root in both snapshots".into());
    }
    if !base.contains_key(changed) && !head.contains_key(changed) {
        return Err("expected changed package in at least one snapshot".into());
    }
    let before = imports(base);
    let after = imports(head);
    let base = impact(base, &before, root, changed);
    let head = impact(head, &after, root, changed);
    let added = after.difference(&before).copied().collect();
    let removed = before.difference(&after).copied().collect();
    let edges = match view {
        View::Imports => Changes::Imports {
            added_imports: added,
            removed_imports: removed,
        },
        View::Soft => Changes::Soft {
            added_soft: added,
            removed_soft: removed,
        },
    };
    Ok(Comparison {
        changes: edges,
        root,
        changed,
        newly_reachable: difference(&head.dependency_parent, &base.dependency_parent),
        no_longer_reachable: difference(&base.dependency_parent, &head.dependency_parent),
        base,
        head,
    })
}

fn main() -> Result<()> {
    let (view, limit, args) = support::arguments()?;
    let [base, head, root, changed] = args.as_slice() else {
        return Err(
            "expected [--soft] [--max-header-bytes N] BASE_CONTENT HEAD_CONTENT ROOT_PACKAGE CHANGED_PACKAGE".into(),
        );
    };
    let base = read_snapshot(Utf8Path::new(base), view, limit)?;
    let head = read_snapshot(Utf8Path::new(head), view, limit)?;
    serde_json::to_writer_pretty(
        io::stdout().lock(),
        &compare(view, &base, &head, root, changed)?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(rows: &[(&str, &[&str])]) -> Snapshot {
        rows.iter()
            .map(|&(name, targets)| {
                let extension = if name.starts_with("Map") {
                    "UMAP"
                } else {
                    "uasset"
                };
                (
                    format!("/Game/{name}"),
                    Package {
                        path: format!("{name}.{extension}").into(),
                        imports: targets.iter().map(|to| format!("/Game/{to}")).collect(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn soft_changes_have_distinct_keys_and_reach_unchanged_maps() -> Result<()> {
        let base = snapshot(&[("Map", &["Label"]), ("Label", &[]), ("Leaf", &[])]);
        let mut head = base.clone();
        head.extend(snapshot(&[("Label", &["Leaf"])]));
        let delta = compare(View::Soft, &base, &head, "/Game/Map", "/Game/Leaf")?;
        assert_eq!(delta.newly_reachable, ["/Game/Leaf"]);
        assert_eq!(delta.head.referring_maps, ["/Game/Map".to_owned()].into());
        let json = serde_json::to_value(delta)?;
        assert_eq!(json["evidence"], "soft_package_references");
        assert_eq!(
            json["added_soft"],
            serde_json::json!([["/Game/Label", "/Game/Leaf"]])
        );
        assert!(json.get("added_imports").is_none());
        Ok(())
    }

    #[test]
    fn replacing_one_route_keeps_the_shared_leaf_and_explains_both_directions() -> Result<()> {
        let base = snapshot(&[
            ("Map", &["B", "A"]),
            ("A", &["Shared", "Old"]),
            ("B", &["Shared"]),
            ("Shared", &["Map"]),
            ("Old", &[]),
            ("MapOther", &["Unknown"]),
        ]);
        let mut head = base.clone();
        head.extend(snapshot(&[
            ("A", &["New"]),
            ("New", &["Leaf"]),
            ("Leaf", &[]),
        ]));
        let delta = compare(View::Imports, &base, &head, "/Game/Map", "/Game/New")?;
        let Changes::Imports {
            added_imports,
            removed_imports,
        } = delta.changes
        else {
            return Err("wrong view".into());
        };
        assert_eq!(
            added_imports,
            [("/Game/A", "/Game/New"), ("/Game/New", "/Game/Leaf")].into()
        );
        assert_eq!(
            removed_imports,
            [("/Game/A", "/Game/Old"), ("/Game/A", "/Game/Shared")].into()
        );
        assert_eq!(delta.newly_reachable, ["/Game/Leaf", "/Game/New"]);
        assert_eq!(delta.no_longer_reachable, ["/Game/Old"]);
        assert_eq!(delta.base.dependency_parent["/Game/Shared"], "/Game/A");
        assert_eq!(delta.head.dependency_parent["/Game/Shared"], "/Game/B");
        assert!(!delta.head.dependency_parent.contains_key("/Game/Map"));
        assert_eq!(delta.head.unresolved, ["/Game/Unknown"].into());
        assert!(delta.base.referencer_next.is_empty());
        assert_eq!(delta.head.referring_maps, ["/Game/Map".to_owned()].into());
        assert_eq!(delta.head.referencer_next["/Game/Map"], "/Game/A");
        assert_eq!(delta.head.referencer_next["/Game/A"], "/Game/New");
        let reverse = compare(View::Imports, &head, &base, "/Game/Map", "/Game/New")?;
        assert_eq!(reverse.base.referencer_next, delta.head.referencer_next);
        assert_eq!(reverse.no_longer_reachable, delta.newly_reachable);
        Ok(())
    }

    #[test]
    fn unchanged_edges_still_explain_a_leaf_edit_but_missing_queries_fail() -> Result<()> {
        let tree = snapshot(&[("Map", &["Asset"]), ("Asset", &[])]);
        let delta = compare(View::Imports, &tree, &tree, "/Game/Map", "/Game/Asset")?;
        assert_eq!(delta.newly_reachable, Vec::<String>::new());
        assert!(
            matches!(delta.changes, Changes::Imports {ref removed_imports, ..} if removed_imports.is_empty())
        );
        assert_eq!(delta.base.referencer_next, delta.head.referencer_next);
        assert_eq!(delta.head.referencer_next["/Game/Map"], "/Game/Asset");
        assert!(compare(View::Imports, &tree, &tree, "/Game/Map", "/Game/Missing").is_err());
        assert!(compare(
            View::Imports,
            &tree,
            &Snapshot::new(),
            "/Game/Map",
            "/Game/Asset"
        )
        .is_err());
        Ok(())
    }
}
