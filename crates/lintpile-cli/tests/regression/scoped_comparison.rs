//! Compare the same proposed bytes across full, explicit, warm, Git range, working and staged checks.
//! The fixture, not the selector under test, identifies the affected diagnostics.
use super::{project_with, run_json, Path, TestRepo, Value};

#[path = "scoped_comparison/inventories.rs"]
mod inventories;
#[cfg(feature = "unreal")]
#[path = "scoped_comparison/packages.rs"]
mod packages;
#[path = "scoped_comparison/types.rs"]
mod types;

struct Pair {
    policy: &'static str,
    reader: &'static str,
    provider: &'static str,
    definition: &'static str,
    token: &'static str,
    rule: &'static str,
    incomplete: Option<&'static str>,
    clone_input: bool,
}

#[derive(Clone, Copy, Debug)]
enum Edit {
    Delete,
    Rename,
    Introduce,
    Move,
    Unreadable,
    Repair,
    Undo,
    Unrelated,
}

fn check(root: &Path, scope: &[&str], files: &[&str], blocked: bool) -> Value {
    let args = [
        &["check", "--require-source", "--format", "json"][..],
        scope,
    ]
    .concat();
    let report = run_json(root, &args, i32::from(blocked));
    let metrics = &report["metrics"];
    assert_eq!(metrics["files_scanned"], files.len(), "{scope:?}");
    // The engine retains one timing per scanned path up to its cap. Require
    // complete evidence for these small fixtures, never compare a top-N sample.
    let mut scanned: Vec<_> = metrics["slowest_files"]
        .as_array()
        .expect("file timings")
        .iter()
        .map(|entry| Path::new(entry["path"].as_str().expect("scanned path")))
        .collect();
    let mut expected: Vec<_> = files.iter().map(Path::new).collect();
    scanned.sort_unstable();
    expected.sort_unstable();
    assert_eq!(scanned, expected, "scanned paths for {scope:?}");
    assert_eq!(
        metrics["enforcement"],
        if blocked { "block" } else { "pass" }
    );
    report
}

fn rows(report: &Value) -> &[Value] {
    report["diagnostics"].as_array().expect("diagnostics")
}

// Require the partner independently: a selector that loses the unchanged reader
// must not turn a missing full-scan finding into a passing comparison.
fn verify_full(full: &Value, pair: &Pair, edit: Edit) {
    let coverage = &full["metrics"]["source_coverage"];
    let unreadable = matches!(edit, Edit::Unreadable);
    let unavailable = unreadable || matches!(edit, Edit::Delete | Edit::Rename);
    for key in ["over_limit", "binary", "symlink"] {
        assert_eq!(coverage[key], 0, "{edit:?} {key}");
    }
    assert_eq!(coverage["invalid_utf8"], usize::from(unreadable));
    assert_eq!(
        coverage["partial_inventories"],
        usize::from(unavailable && pair.incomplete.is_some())
            + usize::from(unreadable && pair.clone_input)
    );
    let mut expected = vec![("smells/python-breakpoint", "other.py")];
    match edit {
        Edit::Repair => {}
        Edit::Unreadable | Edit::Delete | Edit::Rename => {
            if unreadable {
                expected.push(("files/utf8-encoding", pair.provider));
            }
            if let Some(rule) = pair.incomplete {
                expected.push((rule, pair.provider));
            }
        }
        Edit::Introduce | Edit::Move | Edit::Undo | Edit::Unrelated => {
            expected.push((pair.rule, "read.py"));
            let hit = rows(full)
                .iter()
                .find(|d| d["rule_id"] == pair.rule)
                .expect("reader finding");
            let location = &hit["related"][0]["location"];
            let offset = if matches!(edit, Edit::Move) { 2 } else { 0 };
            let start = pair.definition.find(pair.token).expect("provider token") + offset;
            assert_eq!(location["path"], pair.provider);
            assert_eq!(location["span"]["start"], start);
            assert_eq!(location["span"]["end"], start + pair.token.len());
        }
    }
    let mut actual: Vec<_> = rows(full)
        .iter()
        .map(|d| {
            (
                d["rule_id"].as_str().expect("rule"),
                d["location"]["path"].as_str().expect("path"),
            )
        })
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected, "{edit:?}");
}

#[derive(Clone, Copy, Debug)]
enum Scope {
    Provider,
    Reader { omitted_unreadable_clone: bool },
    All,
}

// Order is not evidence. Multiplicity, messages, fingerprints and related spans are.
fn records<'a>(hits: impl Iterator<Item = &'a Value>) -> Vec<String> {
    let mut records: Vec<_> = hits.map(Value::to_string).collect();
    records.sort_unstable();
    records
}

fn compare(full: &Value, scoped: &Value, scope: Scope) {
    let mut expected_coverage = full["metrics"]["source_coverage"].clone();
    // State keys expand the reader to its writer; clones use selected files
    // only. The writer still counts as invalid UTF-8 in both scopes.
    if matches!(
        scope,
        Scope::Reader {
            omitted_unreadable_clone: true
        }
    ) {
        expected_coverage["partial_inventories"] = 0.into();
    }
    assert_eq!(scoped["metrics"]["source_coverage"], expected_coverage);
    // Exclude only the known out-of-scope file checks. Retain complete records,
    // including related locations, and never filter the actual scoped output.
    let expected = records(rows(full).iter().filter(|d| match d["rule_id"].as_str() {
        Some("smells/python-breakpoint") => matches!(scope, Scope::All),
        Some("files/utf8-encoding") => !matches!(scope, Scope::Reader { .. }),
        _ => true,
    }));
    assert_eq!(records(rows(scoped).iter()), expected, "{scope:?}");
}

// Regular files only. The independent full scan always blocks on other.py.
fn full_scan(repo: &TestRepo, files: &[(&str, &[u8])]) -> Value {
    // Materialize from known inputs, not checkout-index (which may convert EOLs).
    let reference = project_with(files);
    assert_eq!(
        repo.git(&["ls-files", "-z"]).split_terminator('\0').count(),
        files.len()
    );
    for &(path, expected) in files {
        assert_eq!(
            repo.git_bytes(&[
                "--no-replace-objects",
                "cat-file",
                "blob",
                &format!(":{path}")
            ]),
            expected,
            "{path}"
        );
    }
    check(
        reference.path(),
        &["--vcs", "none", "--no-cache"],
        &files.iter().map(|&(path, _)| path).collect::<Vec<_>>(),
        true,
    )
}

fn check_git_scopes(
    repo: &TestRepo,
    pair: &Pair,
    edit: Edit,
    valid: &str,
    blocked: bool,
    full: &Value,
) {
    // Deleted paths affect selection but contribute no scanned file.
    let moved = format!("moved-{}", pair.provider);
    let (paths, scope): (&[&str], _) = match edit {
        Edit::Delete => (&[], Scope::Provider),
        Edit::Unrelated => (&[pair.provider, "other.py"], Scope::All),
        Edit::Rename => (&[&moved], Scope::Provider),
        Edit::Introduce | Edit::Move | Edit::Unreadable | Edit::Repair | Edit::Undo => {
            (&[pair.provider], Scope::Provider)
        }
    };
    if matches!(edit, Edit::Delete | Edit::Rename) {
        check_range(repo, pair, paths, valid, blocked, full);
    }
    // Leave an opposing answer on disk. Staged must still read the index.
    let opposite = if blocked { valid } else { pair.definition };
    repo.write_files(&[(pair.provider, opposite.as_bytes())]);
    let staged = check(repo.root(), &["--staged", "--no-cache"], paths, blocked);
    compare(full, &staged, scope);
}

fn check_range(
    repo: &TestRepo,
    pair: &Pair,
    paths: &[&str],
    valid: &str,
    blocked: bool,
    full: &Value,
) {
    let changed = check(repo.root(), &["--changed", "--no-cache"], paths, blocked);
    compare(full, &changed, Scope::Provider);

    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.commit_fixture("remove provider");
    let range = || ["--since", base.trim(), "--no-cache"];
    compare(
        full,
        &check(repo.root(), &range(), paths, blocked),
        Scope::Provider,
    );

    // The range still selects the old graph key. The restored file can
    // supply evidence without becoming a scanned file or fix candidate.
    repo.write_files(&[(pair.provider, valid.as_bytes())]);
    let restored = check(repo.root(), &range(), paths, false);
    assert_eq!(rows(&restored), &[] as &[Value]);
    repo.git(&["reset", "--soft", base.trim()]);
}

fn config(policy: &str) -> String {
    config_with_threshold(policy, "warning")
}

fn config_with_threshold(policy: &str, threshold: &str) -> String {
    format!(
        "[workspace]\nvcs='git'\ncache_dir='.cache'\n[policy]\nfail_on_severity='{threshold}'\n\
         min_fail_confidence='medium'\nfail_on_categories=[]\n{policy}\n"
    )
}

fn exercise(pair: &Pair) {
    let config = config(pair.policy);
    let valid = format!("{}\n", pair.definition.replace("heavy", "haevy"));
    let other = b"breakpoint()\n";
    let repo = TestRepo::new(&[
        ("lintpile.toml", config.as_bytes()),
        ("read.py", pair.reader.as_bytes()),
        (pair.provider, valid.as_bytes()),
        ("other.py", other),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("matching provider");
    repo.write_files(&[(".git/info/exclude", b"/.cache/\n")]);
    let typo = format!("{}\n\n\n", pair.definition);
    let shifted = format!("\n\n{}\n", pair.definition);
    let repaired = format!("\n{valid}");
    let moved = format!("moved-{}", pair.provider);
    let mut original: Vec<Value> = Vec::new();
    for edit in [
        Edit::Introduce,
        Edit::Move,
        Edit::Unreadable,
        Edit::Repair,
        Edit::Undo,
        Edit::Unrelated,
        Edit::Delete,
        Edit::Rename,
    ] {
        let note: &[u8] = if matches!(edit, Edit::Unrelated) {
            b"# note\nbreakpoint()\n"
        } else {
            other
        };
        let mut files: Vec<(&str, &[u8])> = vec![
            ("lintpile.toml", config.as_bytes()),
            ("read.py", pair.reader.as_bytes()),
            ("other.py", note),
        ];
        let bytes: Option<&[u8]> = match edit {
            Edit::Introduce | Edit::Undo | Edit::Unrelated => Some(typo.as_bytes()),
            Edit::Move => Some(shifted.as_bytes()),
            Edit::Unreadable => Some(b"\xff\n"),
            Edit::Repair => Some(repaired.as_bytes()),
            Edit::Delete | Edit::Rename => None,
        };
        repo.write_files(&[("other.py", note)]);
        if let Some(bytes) = bytes {
            files.push((pair.provider, bytes));
            repo.write_files(&[(pair.provider, bytes)]);
        } else {
            // The old path may be untracked after the previous staged check.
            std::fs::remove_file(repo.root().join(pair.provider)).expect("remove old provider");
            if matches!(edit, Edit::Rename) {
                // Same bytes as HEAD, but the declared path no longer exists.
                files.push((&moved, valid.as_bytes()));
                repo.write_files(&[(&moved, valid.as_bytes())]);
                repo.git(&["add", &moved]);
            }
        }
        repo.git(&["add", "-u"]);
        let tree = repo.git(&["write-tree"]);
        let full = full_scan(&repo, &files);
        verify_full(&full, pair, edit);
        let removed = bytes.is_none();
        let blocked = if removed {
            pair.incomplete.is_some()
        } else {
            !matches!(edit, Edit::Repair)
        };
        if !removed {
            let provider = || check(repo.root(), &[pair.provider], &[pair.provider], blocked);
            compare(&full, &provider(), Scope::Provider);
            let warm = provider();
            assert_eq!(warm["metrics"]["cache_hits"], 1);
            compare(&full, &warm, Scope::Provider);
        }
        let reader = check(repo.root(), &["read.py"], &["read.py"], blocked);
        if removed {
            assert_eq!(reader["metrics"]["cache_hits"], 1);
        }
        compare(
            &full,
            &reader,
            Scope::Reader {
                omitted_unreadable_clone: matches!(edit, Edit::Unreadable) && pair.clone_input,
            },
        );

        match edit {
            Edit::Introduce => original = rows(&reader).to_vec(),
            Edit::Move => {
                // Seed the previous witness alone, keeping even the new fingerprint.
                let mut stale = rows(&reader)[0].clone();
                stale["related"] = original[0]["related"].clone();
                assert_ne!(
                    records([&stale].into_iter()),
                    records(rows(&reader).iter()),
                    "stale related location accepted"
                );
            }
            Edit::Undo | Edit::Unrelated => assert_eq!(rows(&reader), original),
            Edit::Unreadable | Edit::Repair | Edit::Delete | Edit::Rename => {}
        }
        check_git_scopes(&repo, pair, edit, &valid, blocked, &full);
        assert_eq!(repo.git(&["write-tree"]), tree);
    }
}

const QUEST: Pair = Pair {
    policy: "[linters.state_keys.quest]\nsources=['read.py','write.py']\nreaders=['flags.get']\nwriters=['flags.set']",
    reader: "flags.get(\"jump_haevy\")\n",
    provider: "write.py",
    definition: r#"flags.set("jump_heavy")"#,
    token: "jump_heavy",
    rule: "state-keys/possible-typo",
    incomplete: None,
    clone_input: true,
};

#[test]
fn quest_writer_edits() {
    exercise(&QUEST);
}

#[test]
fn quest_writer_policy() {
    exercise_policy(&QUEST);
}

const CATALOG: Pair = Pair {
    policy: ACTIONS,
    reader: "input.press(\"jump_haevy\")\n",
    provider: "actions.json",
    definition: r#"{"actions":[{"name":"jump_heavy"}]}"#,
    token: r#""jump_heavy""#,
    rule: "identifiers/unknown",
    incomplete: Some("identifiers/incomplete"),
    clone_input: false,
};

#[test]
fn action_catalog_edits() {
    exercise(&CATALOG);
}

#[test]
fn action_catalog_policy() {
    exercise_policy(&CATALOG);
}

const ACTIONS: &str = "[linters.identifiers.actions]\ncatalog={path='actions.json',records='actions',field='name'}\ncalls=[{path='read.py',function='input.press'}]";

#[test]
fn working_deletion_is_not_an_index_edit_or_an_unscoped_scan() {
    let config = config(ACTIONS);
    let repo = TestRepo::new(&[
        ("lintpile.toml", config.as_bytes()),
        ("read.py", b"input.press('jump_haevy')\n"),
        ("actions.json", br#"{"actions":[{"name":"jump_haevy"}]}"#),
        ("other.py", b"pass\n"),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("initial");
    let typo = b"{\"actions\":[{\"name\":\"jump_heavy\"}]}\n";
    repo.write_files(&[("actions.json", typo)]);
    repo.git(&["add", "actions.json"]);
    std::fs::remove_file(repo.root().join("actions.json")).expect("working deletion");
    let changed = |paths, blocked| check(repo.root(), &["--changed", "--no-cache"], paths, blocked);
    let missing = changed(&[], true);
    assert_eq!(rows(&missing)[0]["rule_id"], "identifiers/incomplete");
    let index = check(
        repo.root(),
        &["--staged", "--no-cache"],
        &["actions.json"],
        true,
    );
    assert_eq!(rows(&index)[0]["rule_id"], "identifiers/unknown");

    repo.git(&["add", "-u"]);
    repo.write_files(&[("actions.json", typo)]);
    compare(&index, &changed(&["actions.json"], true), Scope::Provider);
    repo.git(&["add", "actions.json"]);
    repo.commit_fixture("pre-existing typo");
    std::fs::remove_file(repo.root().join("other.py")).expect("unrelated deletion");
    assert_eq!(rows(&changed(&[], false)), &[] as &[Value]);
}

// Hold both providers fixed. An exact definition masks the near miss if the
// graph uses both, so the blocking case also challenges over-broad discovery.
fn exercise_policy(pair: &Pair) {
    let exact_path = format!("exact-{}", pair.provider);
    let exact = format!("{}\n", pair.definition.replace("heavy", "haevy"));
    let near = format!("{}\n", pair.definition);
    let fixed: [(&str, &[u8]); 3] = [
        (&exact_path, exact.as_bytes()),
        (pair.provider, near.as_bytes()),
        ("other.py", b"breakpoint()\n"),
    ];
    let exact_policy = pair.policy.replace(pair.provider, &exact_path);
    let matching = config(&exact_policy);
    let warning = config(pair.policy);
    let advisory = config_with_threshold(pair.policy, "error");
    // Keep the staged path set identical even on undo.
    let initial = format!("# committed\n{matching}");
    let repo = TestRepo::new(&fixed);
    repo.write_files(&[
        ("read.py", pair.reader.as_bytes()),
        ("lintpile.toml", initial.as_bytes()),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("both providers, exact selected");
    repo.write_files(&[(".git/info/exclude", b"/.cache/\n")]);

    // Staging policy alone does not select an unchanged reader or provider.
    repo.write_files(&[("lintpile.toml", warning.as_bytes())]);
    repo.git(&["add", "lintpile.toml"]);
    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]),
        "lintpile.toml\n"
    );
    repo.write_files(&[("lintpile.toml", matching.as_bytes())]);
    let policy_only = check(repo.root(), &["--staged"], &["lintpile.toml"], false);
    assert_eq!(rows(&policy_only), &[] as &[Value]);

    // Stage the reader once. Only TOML varies across the following snapshots.
    let reader = format!("{}# selected\n", pair.reader);
    repo.write_files(&[("read.py", reader.as_bytes())]);
    repo.git(&["add", "read.py"]);
    let scope = Scope::Reader {
        omitted_unreadable_clone: false,
    };
    let [initial_rows, blocking_rows, advisory_rows, restored_rows] = [
        (&matching, &warning, Edit::Repair, false),
        (&warning, &matching, Edit::Introduce, true),
        (&advisory, &warning, Edit::Introduce, false),
        (&matching, &advisory, Edit::Repair, false),
    ]
    .map(|(policy, opposite, edit, blocked)| {
        repo.write_files(&[("lintpile.toml", policy.as_bytes())]);
        repo.git(&["add", "lintpile.toml"]);
        let tree = repo.git(&["write-tree"]);
        let mut files = fixed.to_vec();
        files.extend([
            ("read.py", reader.as_bytes()),
            ("lintpile.toml", policy.as_bytes()),
        ]);
        let full = full_scan(&repo, &files);
        verify_full(&full, pair, edit);
        let selected = || check(repo.root(), &["read.py"], &["read.py"], blocked);
        compare(&full, &selected(), scope);
        let warm = selected();
        assert_eq!(warm["metrics"]["cache_hits"], 1);
        compare(&full, &warm, scope);
        repo.write_files(&[("lintpile.toml", opposite.as_bytes())]);
        let staged = check(
            repo.root(),
            &["--staged"],
            &["lintpile.toml", "read.py"],
            blocked,
        );
        compare(&full, &staged, scope);
        assert_eq!(repo.git(&["write-tree"]), tree);
        records(rows(&staged).iter())
    });
    // Same file count and exit: a stale provider choice must still be observable.
    assert_ne!(initial_rows, advisory_rows);
    // Only the threshold changed, not the finding or its evidence.
    assert_eq!(blocking_rows, advisory_rows);
    assert_eq!(initial_rows, restored_rows);
}

const UNRESOLVED: &str = "player.py";
const INCOMING: &[u8] = b"score = left(2) + left(3)\n";

fn conflict(delete: bool) -> TestRepo {
    let policy = "[workspace]\nvcs='git'\ninclude=['*.py']\ncache_dir='.cache'\n[policy]\nfail_on_categories=[]\n";
    let rule = super::rule("unwrap", "left($X)", "($X)");
    let repo = TestRepo::new(&[
        ("lintpile.toml", policy.as_bytes()),
        ("rules/unwrap.yaml", rule.as_bytes()),
        (UNRESOLVED, b"score = 0\n"),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("base");
    repo.git(&["checkout", "-qb", "topic"]);
    repo.write_files(&[(UNRESOLVED, INCOMING)]);
    repo.git(&["add", UNRESOLVED]);
    repo.commit_fixture("incoming");
    repo.git(&["checkout", "-q", "main"]);
    if delete {
        repo.git(&["rm", UNRESOLVED]);
    } else {
        repo.write_files(&[(UNRESOLVED, b"score = left(4) + left(5)\n")]);
        repo.git(&["add", UNRESOLVED]);
    }
    repo.commit_fixture("ours");
    let merge = super::fixture_command(repo.root(), "git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "merge",
            "topic",
        ])
        .output()
        .expect("merge");
    assert_eq!(merge.status.code(), Some(1), "{merge:?}");
    assert_eq!(
        repo.git(&["ls-files", "-u"]).lines().count(),
        if delete { 2 } else { 3 }
    );
    repo
}

fn refuse_unmerged(repo: &TestRepo, args: &[&str]) {
    let output = super::command(repo.root())
        .args(args)
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2), "{args:?} {output:?}");
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains("unmerged") && err.contains(UNRESOLVED),
        "{err}"
    );
}

#[test]
fn unmerged_working_inputs_are_read_only_until_staged() {
    for delete in [true, false] {
        let repo = conflict(delete);
        let root = repo.root();
        let stages = repo.git_bytes(&["ls-files", "--stage", "-z"]);
        if !delete {
            repo.git(&["checkout", "--theirs", "--", UNRESOLVED]);
        }
        let statuses = repo.git(&["diff", "--name-status", "--", UNRESOLVED]);
        assert!(statuses.contains("U\tplayer.py"), "{statuses}");
        assert_eq!(statuses.contains("M\tplayer.py"), !delete, "{statuses}");
        let player = root.join(UNRESOLVED);
        assert_eq!(std::fs::read(&player).unwrap(), INCOMING);
        let full = check(root, &["--no-cache"], &[UNRESOLVED], true);
        assert_eq!(rows(&full).len(), 2);
        assert!(rows(&full)
            .iter()
            .all(|hit| hit["rule_id"] == "test/unwrap"));
        for hits in [0, 1] {
            let changed = check(root, &["--changed"], &[UNRESOLVED], true);
            compare(&full, &changed, Scope::All);
            assert_eq!(changed["metrics"]["cache_hits"], hits);
        }
        super::run(root, &["check", "--staged"], 2);
        // A refusal after replacing an earlier sorted candidate is too late.
        repo.write_files(&[("a.py", INCOMING)]);
        for args in [&["fix", "--changed", "--diff"][..], &["fix", "--changed"]] {
            refuse_unmerged(&repo, args);
            assert_eq!(std::fs::read(&player).unwrap(), INCOMING);
            assert_eq!(std::fs::read(root.join("a.py")).unwrap(), INCOMING);
            assert_eq!(repo.git_bytes(&["ls-files", "--stage", "-z"]), stages);
        }
        std::fs::remove_file(root.join("a.py")).unwrap();
        repo.git(&["add", UNRESOLVED]);
        compare(
            &full,
            &check(root, &["--changed", "--no-cache"], &[UNRESOLVED], true),
            Scope::All,
        );
        for _ in 0..2 {
            super::run(root, &["fix", "--changed"], 0);
            assert_eq!(std::fs::read(&player).unwrap(), b"score = (2) + (3)\n");
        }
    }
}

#[test]
fn unmerged_missing_input_is_not_empty_or_outside_policy() {
    let repo = conflict(true);
    let root = repo.root();
    std::fs::remove_file(root.join(UNRESOLVED)).unwrap();
    refuse_unmerged(&repo, &["check", "--changed"]);
    repo.write_files(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['*.py']\nexclude=['player.py']\n[policy]\nfail_on_categories=[]\n",
        ),
        ("other.py", INCOMING),
    ]);
    check(root, &["--changed"], &["other.py"], true);
    super::run(root, &["fix", "--changed"], 0);
    assert_eq!(
        std::fs::read(root.join("other.py")).unwrap(),
        b"score = (2) + (3)\n"
    );
    assert!(!root.join(UNRESOLVED).exists());
}

#[cfg(any(unix, windows))]
#[test]
fn unmerged_link_is_not_a_working_file() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let repo = conflict(true);
    let path = repo.root().join(UNRESOLVED);
    std::fs::remove_file(&path).unwrap();
    repo.write_files(&[("target", INCOMING)]);
    if let Err(error) = symlink("target", &path) {
        #[cfg(windows)]
        if error.raw_os_error() == Some(1314) {
            eprintln!("Skipping symlink test: {error}");
            return;
        }
        panic!("creating symlink: {error}");
    }
    refuse_unmerged(&repo, &["check", "--changed"]);
    refuse_unmerged(&repo, &["fix", "--changed"]);
    assert_eq!(std::fs::read(repo.root().join("target")).unwrap(), INCOMING);
}
