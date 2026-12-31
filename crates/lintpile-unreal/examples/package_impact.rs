//! Compare two trusted, loose project Content trees. See docs/architecture-checks.md.
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::io::Read;
use std::{env, fs, io};

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::graph::{ConditionalGraph, Edge, Guard};
use lintpile_core::{Inventory, Location, UnrealLinterConfig};
use lintpile_unreal::uasset::{is_uasset_path, parse_uasset_header};
use serde::Serialize;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Imports<'a> = BTreeSet<(&'a str, &'a str)>;
type Tree = BTreeMap<String, String>;

#[derive(Clone)]
struct Package {
    path: Utf8PathBuf,
    imports: BTreeSet<String>,
}

type Snapshot = BTreeMap<String, Package>;

fn read_snapshot(root: &Utf8Path) -> Result<Snapshot> {
    let mut packages = Snapshot::new();
    let mut names = BTreeSet::new();
    let limit = u64::try_from(UnrealLinterConfig::default().uasset_max_header_read_bytes)?;
    let mut pending = vec![root.to_owned()];
    let mut bytes = Vec::new();
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let path = Utf8PathBuf::try_from(item.path())?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if item.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(format!("unexpected reparse point: {path:?}").into());
                }
            }
            let kind = item.file_type()?;
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if !kind.is_file() {
                return Err(format!("expected ordinary file or directory: {path:?}").into());
            }
            if !is_uasset_path(&path) {
                continue;
            }
            let relative = path.strip_prefix(root)?;
            let name = format!(
                "/Game/{}",
                relative.with_extension("").as_str().replace('\\', "/")
            );
            if !names.insert(name.to_lowercase()) {
                return Err(format!("ambiguous package: {name:?}").into());
            }
            bytes.clear();
            fs::File::open(&path)?.take(limit).read_to_end(&mut bytes)?;
            let header = parse_uasset_header(&bytes).map_err(|e| format!("{path:?}: {e}"))?;
            if !header.import_table_complete {
                return Err(format!("incomplete import table: {path:?}").into());
            }
            packages.insert(
                name,
                Package {
                    path: relative.to_owned(),
                    imports: header.imported_packages,
                },
            );
        }
    }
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
    let search = |start: &str, direction: petgraph::Direction| -> Tree {
        let edges = imports.iter().map(|&(source, target)| {
            let (from, to) = match direction {
                petgraph::Outgoing => (source, target),
                petgraph::Incoming => (target, source),
            };
            Edge {
                from,
                to,
                kind: (),
                guard: Guard::Always,
                site: Location::file(snapshot[source].path.clone()),
            }
        });
        let graph = ConditionalGraph::new(Inventory::Partial, edges);
        let paths = graph.paths_from(&start, &(), |()| true);
        paths
            .predecessors()
            .filter(|edge| edge.to != start)
            .map(|edge| (edge.to.to_owned(), edge.from.to_owned()))
            .collect()
    };
    let referencer_next = search(changed, petgraph::Incoming);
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
        dependency_parent: search(root, petgraph::Outgoing),
        referencer_next,
        referring_maps,
    }
}

#[derive(Serialize)]
struct Comparison<'a> {
    evidence: &'static str,
    root: &'a str,
    changed: &'a str,
    added_imports: Imports<'a>,
    removed_imports: Imports<'a>,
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
    Ok(Comparison {
        evidence: "observed /Game/ header imports only; not verified hard dependencies",
        root,
        changed,
        added_imports: after.difference(&before).copied().collect(),
        removed_imports: before.difference(&after).copied().collect(),
        newly_reachable: difference(&head.dependency_parent, &base.dependency_parent),
        no_longer_reachable: difference(&base.dependency_parent, &head.dependency_parent),
        base,
        head,
    })
}

fn main() -> Result<()> {
    let args = env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| "expected UTF-8 arguments"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let [base, head, root, changed] = args.as_slice() else {
        return Err("expected BASE_CONTENT HEAD_CONTENT ROOT_PACKAGE CHANGED_PACKAGE".into());
    };
    let base = read_snapshot(Utf8Path::new(base))?;
    let head = read_snapshot(Utf8Path::new(head))?;
    serde_json::to_writer_pretty(io::stdout().lock(), &compare(&base, &head, root, changed)?)?;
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
        let delta = compare(&base, &head, "/Game/Map", "/Game/New")?;
        assert_eq!(
            delta.added_imports,
            [("/Game/A", "/Game/New"), ("/Game/New", "/Game/Leaf")].into()
        );
        assert_eq!(
            delta.removed_imports,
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
        let reverse = compare(&head, &base, "/Game/Map", "/Game/New")?;
        assert_eq!(reverse.base.referencer_next, delta.head.referencer_next);
        assert_eq!(reverse.no_longer_reachable, delta.newly_reachable);
        Ok(())
    }

    #[test]
    fn unchanged_edges_still_explain_a_leaf_edit_but_missing_queries_fail() -> Result<()> {
        let tree = snapshot(&[("Map", &["Asset"]), ("Asset", &[])]);
        let delta = compare(&tree, &tree, "/Game/Map", "/Game/Asset")?;
        assert_eq!(delta.newly_reachable, Vec::<String>::new());
        assert!(delta.removed_imports.is_empty());
        assert_eq!(delta.base.referencer_next, delta.head.referencer_next);
        assert_eq!(delta.head.referencer_next["/Game/Map"], "/Game/Asset");
        assert!(compare(&tree, &tree, "/Game/Map", "/Game/Missing").is_err());
        assert!(compare(&tree, &Snapshot::new(), "/Game/Map", "/Game/Asset").is_err());
        Ok(())
    }
}
