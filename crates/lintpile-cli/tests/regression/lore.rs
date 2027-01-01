//! Offline tests of the documented wrapper protocol. Never invoke a live client.
use super::{command, fs, project_with, Path, TempDir, Value};

const ACTOR: &str = "new actor.py";
const BAD: &[u8] = b"breakpoint()\n";

#[cfg(windows)]
const WRAPPER: &str = "@echo off\r\necho %*>>requests\r\ntype reply\r\n";
#[cfg(unix)]
const WRAPPER: &str = "#!/bin/sh\necho \"$*\" >>requests\ncat reply\n";

fn fixture() -> TempDir {
    let config = "[workspace]\nvcs='lore'\ncache_dir='.cache'\nexclude=['ignored.py']\n\
                  [policy]\nfail_on_categories=[]\n";
    let dir = project_with(&[
        ("lintpile.toml", config),
        ("ok.py", "pass\n"),
        ("wrapper.cmd", WRAPPER),
    ]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            dir.path().join("wrapper.cmd"),
            fs::Permissions::from_mode(0o700),
        )
        .expect("make wrapper executable");
    }
    dir
}

#[track_caller]
fn invoke(root: &Path, args: &[&str], reply: &str, code: i32) -> String {
    fs::write(root.join("reply"), reply).expect("write status response");
    fs::write(root.join("requests"), "").expect("reset request log");
    let out = command(root)
        .env("LINTPILE_LORE_BIN", root.join("wrapper.cmd"))
        .args(args)
        .args(["--vcs", "lore"])
        .output()
        .expect("run CLI");
    let requests = fs::read_to_string(root.join("requests")).expect("read requests");
    assert_eq!(
        requests.trim(),
        if args.contains(&"--since") {
            "diff --name-only old"
        } else {
            "status --short"
        },
        "{args:?}"
    );
    assert_eq!(out.status.code(), Some(code), "{reply:?} {args:?} {out:?}");
    String::from_utf8(if code == 2 { out.stderr } else { out.stdout }).expect("UTF-8 response")
}

#[track_caller]
fn check(root: &Path, scope: &str, reply: &str, code: i32) -> Value {
    let text = invoke(
        root,
        &["check", scope, "--require-source", "--format", "json"],
        reply,
        code,
    );
    serde_json::from_str(&text).expect("check JSON")
}

#[test]
fn missing_status_inputs_cannot_hide_behind_a_warm_peer() {
    let dir = fixture();
    let root = dir.path();
    for scope in ["--changed", "--staged"] {
        let mixed = format!("M ok.py\nM {ACTOR}\n");
        fs::write(root.join(ACTOR), BAD).unwrap();
        let expected = check(root, scope, &mixed, 1);
        assert_eq!(expected["metrics"]["files_scanned"], 2);
        assert_eq!(expected["diagnostics"][0]["location"]["path"], ACTOR);
        assert_eq!(
            expected["diagnostics"][0]["rule_id"],
            "smells/python-breakpoint"
        );
        let warm = check(root, scope, &mixed, 1);
        assert_eq!(warm["diagnostics"], expected["diagnostics"]);
        fs::remove_file(root.join(ACTOR)).unwrap();
        for (prefix, status) in [
            ("M ok.py\n", "M"),
            ("", "A"),
            ("", "?"),
            ("M ok.py\n", "??"),
        ] {
            let reply = format!("{prefix}{status} {ACTOR}\n");
            let error = invoke(root, &["check", scope, "--require-source"], &reply, 2);
            assert!(error.contains(ACTOR), "{error}");
            let error = invoke(
                root,
                &["check", scope, "--no-cache", "--require-source"],
                &reply,
                2,
            );
            assert!(error.contains(ACTOR), "{error}");
        }
        fs::write(root.join(ACTOR), BAD).unwrap();
        assert_eq!(
            check(root, scope, &mixed, 1)["diagnostics"],
            expected["diagnostics"]
        );
    }
}

#[test]
fn omissions_are_not_all_missing_edits() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join(ACTOR), BAD).unwrap();
    for scope in ["--changed", "--staged"] {
        let data = check(
            root,
            scope,
            "D new actor.py\nM ok.py\nA ignored.py\nD gone.py\n",
            0,
        );
        assert_eq!(data["metrics"]["files_scanned"], 1);
        assert_eq!(data["diagnostics"], serde_json::json!([]));
        let error = invoke(root, &["check", scope], "Z other.py\n", 2);
        assert!(error.contains("unsupported Lore status"), "{error}");
    }
    invoke(
        root,
        &["check", "--since", "old", "--require-source"],
        "gone.py\n",
        0,
    );
    fs::write(root.join("ok.py"), b"no newline").unwrap();
    let error = invoke(
        root,
        &["fix", "--changed", "--unsafe-fixes"],
        "M ok.py\nA gone.py\n",
        2,
    );
    assert!(error.contains("gone.py"), "{error}");
    assert_eq!(fs::read(root.join("ok.py")).unwrap(), b"no newline");
}

#[cfg(unix)]
#[test]
fn status_cannot_redirect_through_a_leaf_or_parent_link() {
    use std::os::unix::fs::symlink;
    let dir = fixture();
    let root = dir.path();
    symlink("ok.py", root.join(ACTOR)).unwrap();
    symlink(".", root.join("alias")).unwrap();
    for scope in ["--changed", "--staged"] {
        for path in [ACTOR, "alias/ok.py"] {
            let error = invoke(root, &["check", scope], &format!("M {path}\n"), 2);
            assert!(error.contains(path), "{error}");
        }
    }
}
