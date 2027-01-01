//! Mode-only controls use real index entries, not elevated OS link creation.
use super::super::run;
use super::{check, compare, rows, Scope, TestRepo};
use std::fs;

const POLICY: &[u8] = b"[workspace]\nvcs='git'\ncache_dir='.cache'\nexclude=['Ignored.ini']\n[policy]\nfail_on_severity='warning'\n";
const GAME: &str = "Game Settings.ini";

fn replace(path: &str, previous: &str, bytes: &[u8], companions: &[(&str, &[u8])]) -> TestRepo {
    let repo = TestRepo::new(companions);
    repo.git(&["config", "core.symlinks", "false"]);
    repo.write_files(&[(path, b"Old.ini")]);
    repo.git(&["add", "."]);
    let oid = repo.git(&["rev-parse", &format!(":{path}")]);
    repo.git(&["update-index", "--cacheinfo", previous, oid.trim(), path]);
    repo.commit_fixture("original entry");
    repo.git(&["rm", "--cached", path]);
    repo.write_files(&[(path, bytes)]);
    repo.git(&["add", path]);
    let status = repo.git(&["diff", "--cached", "--name-status", "--", path]);
    assert_eq!(
        status.trim(),
        format!("{}\t{path}", if previous == "120000" { "T" } else { "M" })
    );
    repo
}

#[test]
fn regular_destination_is_checked_but_not_an_implicit_edit_target() {
    for (path, bytes, blocked) in [
        (GAME, &b"[Game]\nSpeed=1"[..], true),
        (GAME, b"[Game]\nSpeed=1\n", false),
        ("Ignored.ini", b"[Game]\nSpeed=1", false),
    ] {
        let repo = replace(path, "120000", bytes, &[("lintpile.toml", POLICY)]);
        let root = repo.root();
        let paths: &[&str] = if path == GAME { &[path] } else { &[] };
        let reference = check(root, &["--no-cache", path], paths, blocked);
        if blocked {
            assert_eq!(rows(&reference)[0]["rule_id"], "files/final-newline");
        }
        for args in [
            &["--staged"][..],
            &["--changed", "--no-cache"],
            &["--changed"],
            &["--changed"],
        ] {
            compare(&reference, &check(root, args, paths, blocked), Scope::All);
        }
        assert_eq!(repo.git_bytes(&["show", &format!(":{path}")]), bytes);
        repo.commit_fixture("regular replacement");
        compare(
            &reference,
            &check(root, &["--since", "HEAD~1"], paths, blocked),
            Scope::All,
        );
        run(root, &["fix", "--unsafe-fixes", "--since", "HEAD~1"], 0);
        assert_eq!(fs::read(root.join(path)).unwrap(), bytes);
    }
}

#[cfg(feature = "arch")]
#[test]
fn type_change_activates_an_unchanged_caller_even_with_another_edit() {
    for mode in ["120000", "100644"] {
        let cycle = b"{\"name\":\"B\",\"references\":[\"A\"]}\n";
        let policy =
            b"[workspace]\nvcs='git'\n[[linters.arch.boundaries]]\nfrom='A'\nforbid=['B']\n";
        let repo = replace(
            "B.asmdef",
            mode,
            cycle,
            &[
                ("lintpile.toml", policy),
                ("A.asmdef", b"{\"name\":\"A\",\"references\":[\"B\"]}\n"),
                ("readme.txt", b"before\n"),
            ],
        );
        repo.write_files(&[("readme.txt", b"after\n")]);
        repo.git(&["add", "readme.txt"]);
        let root = repo.root();
        let expected = check(
            root,
            &["--no-cache"],
            &["lintpile.toml", "A.asmdef", "B.asmdef", "readme.txt"],
            true,
        );
        assert_eq!(rows(&expected).len(), 2);
        for id in ["arch/no-circular-dependencies", "arch/forbidden-dependency"] {
            assert!(rows(&expected)
                .iter()
                .any(|d| d["rule_id"] == id && d["location"]["path"] == "A.asmdef"));
        }
        let verify = |args: &[&str]| {
            compare(
                &expected,
                &check(root, args, &["B.asmdef", "readme.txt"], true),
                Scope::All,
            );
        };
        verify(&["--staged"]);
        verify(&["--changed"]);
        repo.commit_fixture("cycle");
        verify(&["--since", "HEAD~1"]);
    }
}

#[test]
fn working_bytes_win_without_granting_edits_or_replacing_staged_bytes() {
    let good = b"[Game]\nSpeed=1\n";
    let bad = b"[Game]\nSpeed=2";
    let repo = replace(GAME, "120000", good, &[("lintpile.toml", POLICY)]);
    let root = repo.root();
    repo.write_files(&[(GAME, bad)]);
    let reference = check(root, &[GAME], &[GAME], true);
    compare(
        &reference,
        &check(root, &["--changed"], &[GAME], true),
        Scope::All,
    );
    check(root, &["--staged"], &[GAME], false);
    for args in [
        &["fix", "--unsafe-fixes", "--changed", "--diff"][..],
        &["fix", "--unsafe-fixes", "--changed"],
    ] {
        assert!(!run(root, args, 0).contains("+Speed=2"));
        assert_eq!(fs::read(root.join(GAME)).unwrap(), bad);
    }
    assert_eq!(repo.git_bytes(&["show", &format!(":{GAME}")]), good);
    fs::remove_file(root.join(GAME)).unwrap();
    check(root, &["--changed"], &[], false);
    repo.commit_fixture("new regular mode");
    repo.write_files(&[(GAME, bad)]);
    compare(
        &reference,
        &check(root, &["--since", "HEAD~1"], &[GAME], true),
        Scope::All,
    );
    run(root, &["fix", "--unsafe-fixes", GAME], 0);
    assert_eq!(fs::read(root.join(GAME)).unwrap(), b"[Game]\nSpeed=2\n");
}

#[test]
fn reverse_modes_do_not_turn_placeholder_text_into_source() {
    for mode in ["120000", "160000"] {
        let repo = TestRepo::new(&[("lintpile.toml", POLICY), (GAME, b"regular\n")]);
        repo.git(&["config", "core.symlinks", "false"]);
        repo.git(&["add", "."]);
        repo.commit_fixture("regular");
        repo.write_files(&[(GAME, b"target.ini")]);
        let oid = if mode == "120000" {
            repo.git(&["hash-object", "-w", GAME])
        } else {
            repo.git(&["rev-parse", "HEAD"])
        };
        repo.git(&["update-index", "--cacheinfo", mode, oid.trim(), GAME]);
        let root = repo.root();
        if mode == "160000" {
            // A regular file replacing the gitlink on disk is a *second* T.
            assert!(repo.git(&["diff", "--name-status"]).starts_with("T\t"));
            check(root, &["--changed"], &[GAME], true);
            run(root, &["fix", "--unsafe-fixes", "--changed"], 0);
            assert_eq!(fs::read(root.join(GAME)).unwrap(), b"target.ini");
            fs::remove_file(root.join(GAME)).unwrap();
            fs::create_dir(root.join(GAME)).unwrap();
        }
        check(root, &["--changed"], &[], false);
        run(root, &["fix", "--unsafe-fixes", "--changed"], 0);
        repo.commit_fixture("not regular");
        if mode == "160000" {
            fs::remove_dir(root.join(GAME)).unwrap();
            repo.write_files(&[(GAME, b"target.ini")]);
        }
        check(root, &["--since", "HEAD~1"], &[], false);
        run(root, &["fix", "--unsafe-fixes", "--since", "HEAD~1"], 0);
        assert_eq!(fs::read(root.join(GAME)).unwrap(), b"target.ini");
    }
}

#[cfg(unix)]
#[test]
fn working_link_cannot_redirect_a_regular_range_destination() {
    let repo = replace(
        GAME,
        "120000",
        b"regular\n",
        &[("lintpile.toml", POLICY), ("target.ini", b"private")],
    );
    repo.commit_fixture("regular");
    let root = repo.root();
    fs::remove_file(root.join(GAME)).unwrap();
    std::os::unix::fs::symlink("target.ini", root.join(GAME)).unwrap();
    run(root, &["check", "--since", "HEAD~1"], 2);
    run(root, &["fix", "--unsafe-fixes", "--since", "HEAD~1"], 0);
    assert_eq!(fs::read(root.join("target.ini")).unwrap(), b"private");
    assert!(root.join(GAME).is_symlink());
}
