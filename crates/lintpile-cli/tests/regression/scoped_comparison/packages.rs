//! A short witness through A and B need not include every cyclic package.
use super::{check, compare, config, full_scan, records, rows, Path, Scope, TestRepo, Value};
use lintpile_test_support::unreal::build_synthetic_ue5_uasset as asset;

const A: &str = "Content/A.uasset";
const B: &str = "Content/B.uasset";
const C: &str = "Content/C.uasset";
const RULE: &str = "unreal/uasset-circular-reference";
const WITNESS: &str = "Package header import cycle: /Game/A -> /Game/B -> /Game/A";

fn cycle(full: &Value) -> &Value {
    assert_eq!(rows(full).len(), 2);
    let hit = rows(full)
        .iter()
        .find(|d| d["rule_id"] == RULE)
        .expect("full cycle");
    assert_eq!(
        Path::new(hit["location"]["path"].as_str().expect("primary path")),
        Path::new(A)
    );
    assert!(hit["fingerprint"].is_string());
    assert!(rows(full)
        .iter()
        .any(|d| d["rule_id"] == "smells/python-breakpoint"));
    hit
}

#[test]
fn unchanged_imports_determine_the_group_beyond_the_shortest_witness() {
    let policy = config("[targets]\nunreal='5.5'");
    let a = asset("/Game/A", &["/Game/B", "/Game/C"], &[(-1, 1), (-1, 0)]);
    let b = asset("/Game/B", &["/Game/A"], &[(-1, 0)]);
    let outside = asset("/Game/C", &["/Game/D"], &[(-1, 0)]);
    let inside = asset("/Game/C", &["/Game/A"], &[(-1, 0)]);
    let files = |a, b, c| -> [(&str, &[u8]); 5] {
        [
            ("lintpile.toml", policy.as_bytes()),
            ("other.py", b"breakpoint()\n"),
            (A, a),
            (B, b),
            (C, c),
        ]
    };
    let base = files(&a, &b, &outside);
    let repo = TestRepo::new(&base);
    repo.git(&["add", "."]);
    repo.commit_fixture("A and B import each other; C cannot return to A");
    let smaller = full_scan(&repo, &base);
    assert_eq!(cycle(&smaller)["message"], WITNESS);
    let scope = [A, B, C];
    let selected = || check(repo.root(), &scope, &[A, B, C], true);
    compare(&smaller, &selected(), Scope::Provider);

    // Only C changes. Unchanged A and B remain warm, but A's group grows.
    repo.write_files(&[(C, &inside)]);
    repo.git(&["add", C]);
    let full = full_scan(&repo, &files(&a, &b, &inside));
    assert_eq!(
        cycle(&full)["message"],
        format!("{WITNESS}; group members: /Game/A, /Game/B, /Game/C")
    );
    assert_ne!(cycle(&smaller)["fingerprint"], cycle(&full)["fingerprint"]);
    let warm = selected();
    assert_eq!(warm["metrics"]["cache_hits"], 2);
    compare(&full, &warm, Scope::Provider);

    // Select A and B for Git without changing either header. Until #865,
    // omitting these trailing bytes leaves only C selected and loses the cycle.
    let a = [a.as_slice(), &[0]].concat();
    let b = [b.as_slice(), &[0]].concat();
    repo.write_files(&[(A, &a), (B, &b)]);
    repo.git(&["add", A, B]);
    let tree = repo.git(&["write-tree"]);
    let proposed = full_scan(&repo, &files(&a, &b, &inside));
    assert_eq!(records(rows(&proposed).iter()), records(rows(&full).iter()));
    repo.write_files(&[(C, &outside)]);
    compare(&smaller, &selected(), Scope::Provider);
    let mut staged = check(repo.root(), &["--staged", "--no-cache"], &[A, B, C], true);
    // Git uses slashes; the full walk uses native separators. Check the path
    // before aligning that one field. Never rewrite messages or fingerprints.
    let path = &mut staged["diagnostics"][0]["location"]["path"];
    assert_eq!(*path, A);
    *path = A.replace('/', std::path::MAIN_SEPARATOR_STR).into();
    compare(&proposed, &staged, Scope::Provider);
    assert_eq!(repo.git(&["write-tree"]), tree);
}

#[test]
fn staged_descriptor_and_mixed_case_packages_form_one_snapshot() {
    const MAP: &str = "Content/X.UMAP";
    const PLUGIN: &str = "Plugins/Folder/Content/X.UaSsEt";
    const MANIFEST: &str = "Plugins/Folder/P.uplugin";
    let policy = config("[targets]\nunreal='5.5'");
    let repo = TestRepo::new(&[("lintpile.toml", policy.as_bytes())]);
    repo.git(&["add", "."]);
    repo.commit_fixture("empty project");
    let map = asset("/Game/X", &["/P/X"], &[(-1, 0)]);
    let plugin = asset("/P/X", &["/Game/X"], &[(-1, 0)]);
    repo.write_files(&[
        (MAP, &map),
        (PLUGIN, &plugin),
        (
            MANIFEST,
            br#"{"FileVersion":3,"CanContainContent":true}
"#,
        ),
    ]);
    repo.git(&["add", "."]);
    let paths = [MAP, PLUGIN, MANIFEST];
    let full = check(
        repo.root(),
        &["--no-cache"],
        &["lintpile.toml", MAP, PLUGIN, MANIFEST],
        true,
    );
    let [hit] = rows(&full) else {
        panic!("expected one cycle: {}", full["diagnostics"])
    };
    assert_eq!(hit["rule_id"], RULE);
    assert_eq!(
        hit["message"],
        "Package header import cycle: /Game/X -> /P/X -> /Game/X"
    );
    let selected = check(repo.root(), &paths, &paths, true);
    assert_eq!(records(rows(&selected).iter()), records(rows(&full).iter()));
    repo.write_files(&[(
        MANIFEST,
        br#"{"FileVersion":3,"CanContainContent":false}
"#,
    )]);
    let staged = check(repo.root(), &["--staged", "--no-cache"], &paths, true);
    let [saved] = rows(&staged) else {
        panic!("expected staged cycle")
    };
    assert_eq!(saved["location"]["path"], MAP);
    assert_eq!(saved["message"], hit["message"]);
    assert_eq!(saved["fingerprint"], hit["fingerprint"]);
}

#[test]
fn staged_editor_registrations_do_not_use_working_copy_evidence() {
    const X: &str = "Plugins/Folder/Content/X.uasset";
    const Y: &str = "Plugins/Folder/Content/Y.umap";
    const DESCRIPTOR: &str = "Plugins/Folder/P.uplugin";
    const EXPORT: &str = "Evidence/packages.json";
    let policy=config("[targets]\nunreal='5.9'\n[linters.unreal.package_registrations]\npath='Evidence/packages.json'\nengine='5.9-cl1'\nrevision='abc'");
    let repo = TestRepo::new(&[("lintpile.toml", policy.as_bytes())]);
    repo.git(&["add", "."]);
    repo.commit_fixture("expect editor registrations");
    let x = asset("/P/X", &["/P/Y"], &[(-1, 0)]);
    let y = asset("/P/Y", &["/P/X"], &[(-1, 0)]);
    let export = format!(
        "{}\n",
        serde_json::json!({"version":1,"engine":"5.9-cl1","revision":"abc","bindings":[{"path":X,"package":"/P/X"},{"path":Y,"package":"/P/Y"}]})
    );
    repo.write_files(&[
        (X, &x),
        (Y, &y),
        (
            DESCRIPTOR,
            b"{\"FileVersion\":3,\"CanContainContent\":true,\"ExplicitlyLoaded\":true}\n",
        ),
        (EXPORT, export.as_bytes()),
    ]);
    repo.git(&["add", "."]);
    let paths = [X, Y, DESCRIPTOR, EXPORT];
    let selected = check(repo.root(), &paths, &paths, true);
    let [hit] = rows(&selected) else {
        panic!("expected registered cycle")
    };
    assert_eq!(hit["rule_id"], RULE);
    assert_eq!(
        hit["message"],
        "Package header import cycle: /P/X -> /P/Y -> /P/X"
    );
    repo.write_files(&[(EXPORT, export.replace("abc", "old").as_bytes())]);
    let staged = check(repo.root(), &["--staged", "--no-cache"], &paths, true);
    let [saved] = rows(&staged) else {
        panic!("expected registered staged cycle")
    };
    assert_eq!(saved["location"]["path"], X);
    assert_eq!(saved["fingerprint"], hit["fingerprint"]);
}
