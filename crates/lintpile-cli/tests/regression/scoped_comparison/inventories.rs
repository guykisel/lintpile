use super::{check, config_with_threshold, rows, TestRepo};

fn exercise(policy: &str, rule: &str, direct: bool) {
    let policy = config_with_threshold(policy, "error");
    let repo = TestRepo::new(&[
        ("lintpile.toml", policy.as_bytes()),
        ("A.py", b"pass\n"),
        ("B.py", b"set_quest('harbor_repaired', True)\n"),
        ("C.py", b"\x81\n"),
        ("quest.json", b"{\"id\":\"harbor_repaired\"}\n"),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("two inventories");
    repo.write_files(&[
        (".git/info/exclude", b"/.cache/\n"),
        ("A.py", b"get_quest('harbour_repaired')\n"),
    ]);
    repo.git(&["add", "A.py"]);
    let root = repo.root();
    let full = check(
        root,
        &[],
        &["lintpile.toml", "A.py", "B.py", "C.py", "quest.json"],
        true,
    );
    let typo = rows(&full)
        .iter()
        .find(|row| row["rule_id"] == rule)
        .expect("full typo");
    let verify = |scope: &[&str], blocked| {
        let report = check(root, scope, &["A.py"], blocked);
        assert_eq!(
            report["metrics"]["source_coverage"]["invalid_utf8"],
            usize::from(blocked)
        );
        assert!(rows(&report).contains(typo));
        if !blocked {
            assert_eq!(rows(&report), std::slice::from_ref(typo));
        }
    };
    for scope in [["A.py"], ["--changed"], ["--staged"]] {
        verify(&scope, direct);
    }
    // Disk repair cannot repair the index. Selecting the bridge itself activates both.
    repo.write_files(&[("C.py", b"pass\n")]);
    verify(&["A.py"], false);
    verify(&["--staged"], direct);
    repo.write_files(&[("C.py", b"\x81\n")]);
    check(root, &["A.py", "B.py"], &["A.py", "B.py"], true);
}

#[test]
fn state_keys_activate_only_direct_inventories() {
    for (member, direct) in [("B.py", false), ("A.py", true)] {
        exercise(
            &format!(
                r#"[linters.state_keys.quest]
sources=["A.py","B.py"]
readers=["get_quest"]
writers=["set_quest"]
[linters.state_keys.badge]
sources=["{member}","C.py"]
readers=["get_badge"]
writers=["set_badge"]"#
            ),
            "state-keys/possible-typo",
            direct,
        );
    }
}

#[test]
fn identifiers_activate_only_direct_inventories() {
    for (member, direct) in [("B.py", false), ("A.py", true)] {
        exercise(
            &format!(
                r#"[linters.identifiers.quest]
catalog={{path="quest.json",field="id"}}
calls=[{{path="A.py",function="get_quest"}},{{path="B.py",function="get_quest"}}]
[linters.identifiers.badge]
catalog={{path="quest.json",field="id"}}
calls=[{{path="{member}",function="get_badge"}},{{path="C.py",function="get_badge"}}]"#
            ),
            "identifiers/unknown",
            direct,
        );
    }
}
