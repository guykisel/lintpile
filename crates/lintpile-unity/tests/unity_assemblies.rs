use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{LintpileConfig, Span};
use lintpile_resolution::resolution::Resolution;
use lintpile_test_support::workspace;
use lintpile_unity::unity_assemblies::Assemblies;
use std::collections::BTreeSet;

const A: &str = "a123456789abcdefa123456789abcdef";
const B: &str = "b123456789abcdefb123456789abcdef";
const OWNER: &str = "Scripts/link.asmref";
const CLIENT: &str = "Client.asmdef";
const TARGET: &str = "Provider.asmdef";

fn meta(id: &str) -> Vec<u8> {
    format!("\u{feff}fileFormatVersion: 2\r\nguid: {id}\r\nAssemblyDefinitionImporter:\r\n  externalObjects: {{}}\r\n").into_bytes()
}

fn active(paths: &[&str]) -> BTreeSet<Utf8PathBuf> {
    paths.iter().map(Utf8PathBuf::from).collect()
}

#[test]
fn identical_selectors_stay_in_their_project_after_move_and_rename() {
    let config = LintpileConfig::default();
    let mut inputs = vec![];
    for (root, path, name) in [
        ("ship", TARGET, "Safe"),
        ("demo", "New/Provider.asmdef", "Restricted2"),
    ] {
        inputs.extend([
            (
                format!("{root}/{CLIENT}"),
                format!(
                    r#"{{"name":"Client","references":["GUID:{}"]}}"#,
                    A.to_uppercase()
                )
                .into_bytes(),
            ),
            (format!("{root}/{CLIENT}.meta"), meta(B)),
            (
                format!("{root}/{path}"),
                format!("\u{feff}{{\"name\":\"{name}\"}}").into_bytes(),
            ),
            (format!("{root}/{path}.meta"), meta(A)),
            (
                format!("{root}/{OWNER}"),
                format!(r#"{{"reference":"GUID:{A}"}}"#).into_bytes(),
            ),
        ]);
    }
    let ws = workspace(
        inputs
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.clone())),
    );
    for (root, path, name) in [
        ("demo", "New/Provider.asmdef", "Restricted2"),
        ("ship", TARGET, "Safe"),
    ] {
        let client = format!("{root}/{CLIENT}");
        let provider = format!("{root}/{path}");
        let index = Assemblies::new(
            &active(&[&client, &provider, &format!("{root}/{OWNER}")]),
            &ws,
            &config,
        )
        .unwrap();
        let links = index.dependencies(Utf8Path::new(&client)).unwrap();
        assert_eq!(links.len(), 1);
        let owner = index
            .owner(Utf8Path::new(&format!("{root}/{OWNER}")))
            .unwrap();
        assert_eq!(links[0], owner);
        let Resolution::Unique(hit) = owner else {
            panic!("expected one assembly")
        };
        assert_eq!(hit.provider.as_str(), provider);
        assert_eq!(hit.sites[0].path, format!("{provider}.meta"));
        assert_eq!(hit.sites[0].span, Some(Span::new(31, 63)));
        assert_eq!(index.name(hit.provider), Some(name));
        assert_eq!(index.dependencies(hit.provider).unwrap(), []);
    }
}

#[test]
fn names_and_ids_have_independent_coverage_and_conflicts() {
    let config = LintpileConfig::default();
    let client = Utf8Path::new(CLIENT);
    let owner = Utf8Path::new(OWNER);
    let target = br#"{"name":"Runtime"}"#.to_vec();
    let ws = workspace([
        (
            CLIENT,
            format!(
                r#"{{"name":"Client","references":["Runtime","GUID:{A}","GUID:bad","Runtime"]}}"#
            )
            .into_bytes(),
        ),
        ("Client.asmdef.meta", meta(B)),
        (TARGET, target.clone()),
        ("Provider.asmdef.meta", meta(A)),
        (OWNER, br#"{"reference":"Runtime"}"#.to_vec()),
        ("Other.asmdef", br#"{"name":"Other"}"#.to_vec()),
        ("Other.asmdef.meta", meta(A)),
        ("Copy.asmdef", target),
        ("Copy.asmdef.meta", meta(&"c".repeat(32))),
        ("Sparse.asmdef", br#"{"name":"Sparse"}"#.to_vec()),
        (
            "Sparse.asmdef.meta",
            format!("fileFormatVersion: 2\nguid: {B}\nMonoImporter:").into_bytes(),
        ),
        ("Bad.asmdef", b"{".to_vec()),
        ("Bad.asmref", b"null".to_vec()),
    ]);
    let check = |extra: &[&str]| {
        let mut paths = active(&[CLIENT, OWNER]);
        paths.extend(active(extra));
        Assemblies::new(&paths, &ws, &config).unwrap()
    };
    let removed = check(&[]);
    assert_eq!(removed.owner(owner), Some(Resolution::Missing));
    assert_eq!(
        removed.dependencies(client).unwrap(),
        [
            Resolution::Missing,
            Resolution::Missing,
            Resolution::Unsupported,
            Resolution::Missing
        ]
    );
    let sparse = check(&[TARGET, "Sparse.asmdef"]);
    let links = sparse.dependencies(client).unwrap();
    let Resolution::Unique(hit) = &links[0] else {
        panic!("name is known")
    };
    assert_eq!(hit.provider.as_str(), TARGET);
    assert_eq!(hit.sites[0].path, TARGET);
    assert_eq!(links[0], links[3]);
    assert_eq!(sparse.owner(owner).as_ref(), Some(&links[0]));
    assert!(
        matches!(&links[1],Resolution::Incomplete{visible:Some(candidate),unexamined} if candidate.provider.as_str()==TARGET && *unexamined==&active(&["Sparse.asmdef"]))
    );
    let duplicate = check(&[TARGET, "Other.asmdef", "Sparse.asmdef"]);
    assert!(matches!(
        duplicate.dependencies(client).unwrap().as_slice(),
        [Resolution::Unique(_), Resolution::Ambiguous { .. }, ..]
    ));
    let copy = check(&[TARGET, "Copy.asmdef"]);
    assert!(matches!(
        copy.dependencies(client).unwrap().as_slice(),
        [Resolution::Ambiguous { .. }, Resolution::Unique(_), ..]
    ));
    assert!(matches!(
        copy.owner(owner),
        Some(Resolution::Ambiguous { .. })
    ));
    for bad in ["Bad.asmdef", "Absent.asmdef"] {
        let index = check(&[bad, "Bad.asmref"]);
        assert!(matches!(
            index.owner(owner),
            Some(Resolution::Incomplete { visible: None, .. })
        ));
        assert!(index.dependencies(Utf8Path::new(bad)).is_none());
        assert!(index.owner(Utf8Path::new("Bad.asmref")).is_none());
    }
    assert!(Assemblies::new(&active(&["Game.cs"]), &ws, &config).is_none());
}

#[test]
fn sidecar_only_changes_affect_both_callers_without_changing_membership() {
    let config = LintpileConfig::default();
    let paths = active(&[CLIENT, TARGET, OWNER]);
    let build = |sidecar: Option<Vec<u8>>| {
        let mut inputs = vec![
            (
                CLIENT,
                format!(r#"{{"name":"Client","references":["GUID:{A}"]}}"#).into_bytes(),
            ),
            ("Client.asmdef.meta", meta(B)),
            (TARGET, br#"{"name":"Runtime"}"#.to_vec()),
            (OWNER, format!(r#"{{"reference":"GUID:{A}"}}"#).into_bytes()),
        ];
        if let Some(bytes) = sidecar {
            inputs.push(("Provider.asmdef.meta", bytes));
        }
        Assemblies::new(&paths, &workspace(inputs), &config).unwrap()
    };
    let query = |index: &Assemblies| {
        let owner = index.owner(Utf8Path::new(OWNER)).unwrap();
        assert_eq!(index.dependencies(Utf8Path::new(CLIENT)).unwrap(), [owner]);
    };
    let original = build(Some(meta(A)));
    let changed = build(Some(meta(&"d".repeat(32))));
    let missing = build(None);
    let restored = build(Some(meta(A)));
    for index in [&original, &changed, &missing, &restored] {
        query(index);
    }
    let path = Utf8Path::new(OWNER);
    assert!(matches!(original.owner(path), Some(Resolution::Unique(_))));
    assert_eq!(changed.owner(path), Some(Resolution::Missing));
    assert!(matches!(
        missing.owner(path),
        Some(Resolution::Incomplete { visible: None, .. })
    ));
    assert_eq!(restored.owner(path), original.owner(path));
}

#[test]
fn occurrence_identity_precedes_resolution_and_policy() {
    let ws = workspace([
        (
            CLIENT,
            r#"{"name":"Game","references":["Été","Outside","Été","GUID:bad","Copy"]}"#
                .as_bytes()
                .to_vec(),
        ),
        (TARGET, r#"{"name":"Été"}"#.as_bytes().to_vec()),
        (
            "A.asmdef",
            br#"{"name":"Copy","references":["Outside"]}"#.to_vec(),
        ),
        ("B.asmdef", br#"{"name":"Copy"}"#.to_vec()),
        ("Bad.asmdef", b"{".to_vec()),
    ]);
    let mut paths = active(&[TARGET, CLIENT, "B.asmdef", "A.asmdef"]);
    let config = LintpileConfig::default();
    let index = Assemblies::new(&paths, &ws, &config).unwrap();
    let rows: Vec<_> = index.references().collect();
    assert_eq!(
        rows.iter()
            .map(|(r, _)| (r.owner.as_str(), r.ordinal, r.selector))
            .collect::<Vec<_>>(),
        [
            ("A.asmdef", 0, "Outside"),
            (CLIENT, 0, "Été"),
            (CLIENT, 1, "Outside"),
            (CLIENT, 2, "Été"),
            (CLIENT, 3, "GUID:bad"),
            (CLIENT, 4, "Copy")
        ]
    );
    assert!(matches!(&rows[1].1, Resolution::Unique(hit) if hit.provider == TARGET));
    assert_eq!(rows[1].1, rows[3].1);
    assert_eq!(rows[2].1, Resolution::Missing);
    assert_eq!(rows[4].1, Resolution::Unsupported);
    assert!(
        matches!(&rows[5].1, Resolution::Ambiguous { matches,.. } if matches.keys().cloned().collect::<BTreeSet<_>>() == active(&["A.asmdef","B.asmdef"]))
    );
    paths.insert("Bad.asmdef".into());
    let partial = Assemblies::new(&paths, &ws, &config).unwrap();
    let seen: BTreeSet<_> = partial.declarations().map(|(p, _)| p.to_owned()).collect();
    assert_eq!(
        paths.difference(&seen).cloned().collect::<BTreeSet<_>>(),
        active(&["Bad.asmdef"])
    );
    assert!(
        matches!(partial.references().nth(1).unwrap().1, Resolution::Incomplete{visible:Some(hit),..} if hit.provider == TARGET)
    );
}
