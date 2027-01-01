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
    assert_eq!(
        rows(&check(repo.root(), &[C], &[C], false)),
        &[] as &[Value]
    );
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
    let warm = check(repo.root(), &[A, B], &[A, B], true);
    assert_eq!(warm["metrics"]["cache_hits"], 2);
    compare(&full, &warm, Scope::Provider);

    // Only C is staged. Its header points back to A, but the shorter cycle
    // displayed in the message does not visit C.
    for path in [A, B, C] {
        let single = check(repo.root(), &[path], &[path], true);
        compare(&full, &single, Scope::Provider);
    }
    let tree = repo.git(&["write-tree"]);
    repo.write_files(&[(C, &outside)]);
    compare(&smaller, &selected(), Scope::Provider);
    // Neither the selected header nor the unchanged partner comes from disk.
    repo.write_files(&[(A, &a[..3])]);
    compare_git(&repo, &full, &["--staged", "--no-cache"]);
    assert_eq!(repo.git(&["write-tree"]), tree);
    repo.write_files(&[(A, &a), (C, &inside)]);
    compare_git(&repo, &full, &["--changed"]);
    repo.commit_fixture("C joins the group");
    compare_git(&repo, &full, &["--since", "HEAD~1"]);
}

fn compare_git(repo: &TestRepo, full: &Value, args: &[&str]) {
    let mut report = check(repo.root(), args, &[C], true);
    // Git uses slash paths, the independent full walk uses native separators.
    let hit = &mut report["diagnostics"][0];
    assert_eq!(
        hit["related"].as_array().expect("related locations").len(),
        2
    );
    for (i, path) in [A, B, C].into_iter().enumerate() {
        let location = if i == 0 {
            &mut hit["location"]
        } else {
            &mut hit["related"][i - 1]["location"]
        };
        assert_eq!(
            Path::new(location["path"].as_str().expect("group member path")),
            Path::new(path)
        );
        location["path"] = path.replace('/', std::path::MAIN_SEPARATOR_STR).into();
    }
    compare(full, &report, Scope::Provider);
}

#[test]
fn unavailable_partner_is_not_a_clean_negative() {
    let policy = config("[targets]\nunreal='5.5'");
    let a = asset("/Game/A", &["/Game/B"], &[(-1, 0)]);
    let b = asset("/Game/B", &["/Game/B"], &[]);
    let map = "Content/B.umap";
    let repo = TestRepo::new(&[("lintpile.toml", policy.as_bytes()), (A, &a), (map, &b)]);
    for (bytes, partial) in [(&b[..3], true), (&b[..], false)] {
        repo.write_files(&[(map, bytes)]);
        let report = check(repo.root(), &[A], &[A], partial);
        assert_eq!(rows(&report), &[] as &[Value]);
        assert_eq!(
            report["metrics"]["source_coverage"]["partial_inventories"],
            usize::from(partial)
        );
    }
}

#[test]
fn selecting_a_smaller_witness_does_not_reopen_a_baselined_group() {
    let policy = config("[targets]\nunreal='5.5'");
    let a = asset("/Game/A", &["/Game/B", "/Game/C"], &[(-1, 0), (-1, 1)]);
    let b = asset("/Game/B", &["/Game/A"], &[(-1, 0)]);
    let c = asset("/Game/C", &["/Game/D"], &[(-1, 0)]);
    let d = asset("/Game/D", &["/Game/A"], &[(-1, 0)]);
    let repo = TestRepo::new(&[
        ("lintpile.toml", policy.as_bytes()),
        (A, &a),
        (B, &b),
        (C, &c),
        ("Content/D.umap", &d),
    ]);
    super::super::run(
        repo.root(),
        &["check", "--shadow", "--write-baseline", "approved.json"],
        0,
    );
    let report = check(
        repo.root(),
        &[A, B, "--baseline", "approved.json"],
        &[A, B],
        false,
    );
    assert_eq!(rows(&report), &[] as &[Value]);
    repo.write_files(&[(C, &asset("/Game/C", &["/Game/C"], &[]))]);
    let changed = check(
        repo.root(),
        &[A, B, "--baseline", "approved.json"],
        &[A, B],
        true,
    );
    assert_eq!(rows(&changed)[0]["message"], WITNESS);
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
    let single = check(repo.root(), &[PLUGIN], &[PLUGIN], true);
    assert_eq!(records(rows(&single).iter()), records(rows(&full).iter()));
    assert_eq!(records(rows(&selected).iter()), records(rows(&full).iter()));
    repo.write_files(&[(
        MANIFEST,
        br#"{"FileVersion":3,"CanContainContent":false}
"#,
    )]);
    // The descriptor alone does not request the now-unavailable package graph.
    check(repo.root(), &[MANIFEST], &[MANIFEST], false);
    let staged = check(repo.root(), &["--staged", "--no-cache"], &paths, true);
    let [saved] = rows(&staged) else {
        panic!("expected staged cycle")
    };
    assert_eq!(saved["location"]["path"], MAP);
    assert_eq!(saved["message"], hit["message"]);
    assert_eq!(saved["fingerprint"], hit["fingerprint"]);
    repo.commit_fixture("plugin content mount");
    let mut changed = plugin;
    changed.push(0);
    repo.write_files(&[(PLUGIN, &changed)]);
    repo.git(&["add", PLUGIN]);
    let single = check(repo.root(), &["--staged"], &[PLUGIN], true);
    assert_eq!(rows(&single), rows(&staged));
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
    let single = check(repo.root(), &[Y], &[Y], true);
    assert_eq!(rows(&single), rows(&selected));
    repo.write_files(&[(EXPORT, export.replace("abc", "old").as_bytes())]);
    let staged = check(repo.root(), &["--staged", "--no-cache"], &paths, true);
    let [saved] = rows(&staged) else {
        panic!("expected registered staged cycle")
    };
    assert_eq!(saved["location"]["path"], X);
    assert_eq!(saved["fingerprint"], hit["fingerprint"]);
    repo.commit_fixture("registered explicit plugin");
    let mut changed = y;
    changed.push(0);
    repo.write_files(&[(Y, &changed)]);
    repo.git(&["add", Y]);
    let single = check(repo.root(), &["--staged"], &[Y], true);
    assert_eq!(rows(&single), rows(&staged));
}
