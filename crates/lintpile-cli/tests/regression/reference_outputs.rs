//! Refusal must preserve both the physical files and Git's view of the staged base.
use super::{command, fixture_command, fs, run_json, TestRepo};
use std::path::Path;

fn git(root: &Path, args: &[&str]) -> String {
    let result = fixture_command(root, "git")
        .args(args)
        .output()
        .expect("Git reference fixture");
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).expect("Git reference fixture")
}

fn protect(root: &Path, targets: &[&str]) {
    let resolve = |name: &str| root.join(git(root, &["rev-parse", "--git-path", name]).trim_end());
    let head = resolve("HEAD");
    let index = resolve("index");
    let head_bytes = fs::read(&head).expect("Git reference fixture");
    let index_bytes = fs::read(&index).expect("Git reference fixture");
    let commit = git(root, &["rev-parse", "--verify", "HEAD"]);
    let report = root.join("prior.log");
    fs::write(&report, "previous").expect("Git reference fixture");
    let alias = root.join("alias.log");
    let check = ["check", "--staged", "--shadow", "--format", "json"];
    for name in targets {
        let file = resolve(name);
        let original = fs::read(&file).expect("Git reference fixture");
        fs::hard_link(&file, &alias).expect("Git reference fixture");
        for (output, baseline) in [
            (file.to_str().expect("Git reference fixture"), "new.log"),
            ("prior.log", "alias.log"),
        ] {
            let out = command(root)
                .args(check)
                .args(["--output", output, "--write-baseline", baseline])
                .output()
                .expect("Git reference fixture");
            let error = String::from_utf8(out.stderr).expect("Git reference fixture");
            assert_eq!(out.status.code(), Some(2), "{name}: {error}");
            assert!(
                error.contains("reference") && error.contains("separate"),
                "{error}"
            );
            assert!(!error.contains(commit.trim()));
            assert_eq!(fs::read(&file).expect("Git reference fixture"), original);
            assert_eq!(fs::read(&head).expect("Git reference fixture"), head_bytes);
            assert_eq!(
                fs::read(&index).expect("Git reference fixture"),
                index_bytes
            );
            assert_eq!(
                fs::read(&report).expect("Git reference fixture"),
                b"previous"
            );
            assert!(!root.join("new.log").exists());
            assert!(!root.join("events.log").exists());
            assert_eq!(git(root, &["rev-parse", "--verify", "HEAD"]), commit);
            assert_eq!(git(root, &["show", ":hero.py"]), "# staged\n");
            assert_eq!(
                fs::read(root.join("hero.py")).expect("Git reference fixture"),
                b"# working\n"
            );
        }
        fs::remove_file(&alias).expect("Git reference fixture");
    }
    for _ in 0..2 {
        let result = run_json(root, &check, 0);
        assert_eq!(result["metrics"]["files_scanned"], 1);
        assert_eq!(git(root, &["rev-parse", "--verify", "HEAD"]), commit);
    }
    assert_eq!(
        fs::read_to_string(root.join("events.log"))
            .expect("Git reference fixture")
            .lines()
            .count(),
        2
    );
}

fn base() -> TestRepo {
    let repo = TestRepo::new(&[
        ("hero.py", b"pass\n".as_slice()),
        ("lintpile.toml", b"[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n"),
    ]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    repo
}

fn stage(root: &Path) {
    fs::write(root.join("hero.py"), "# staged\n").expect("Git reference fixture");
    git(root, &["add", "hero.py"]);
    fs::write(root.join("hero.py"), "# working\n").expect("Git reference fixture");
}

#[test]
fn symbolic_head_and_its_backing_files_are_inputs() {
    let repo = base();
    repo.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
    repo.git(&["symbolic-ref", "HEAD", "refs/heads/alias"]);
    stage(repo.root());
    protect(
        repo.root(),
        &["HEAD", "refs/heads/alias", "refs/heads/main"],
    );
}

#[test]
fn linked_worktrees_protect_detached_head_and_common_packed_refs() {
    let repo = base();
    let dir = super::project();
    let root = dir.path().join("linked");
    repo.git(&["worktree", "add", "-b", "topic", root.to_str().unwrap()]);
    repo.git(&["pack-refs", "--all"]);
    assert!(!repo.root().join(".git/refs/heads/topic").exists());
    stage(&root);
    protect(&root, &["packed-refs", "HEAD", "commondir"]);
    fs::remove_file(root.join("events.log")).unwrap();
    git(&root, &["switch", "--detach"]);
    protect(&root, &["HEAD"]);
}

#[test]
fn changed_fix_refuses_telemetry_aliasing_head() {
    let repo = base();
    let root = repo.root();
    let head = root.join(".git/HEAD");
    let before = fs::read(&head).unwrap();
    fs::hard_link(&head, root.join("events.log")).unwrap();
    fs::write(root.join("hero.py"), "# edit").unwrap();
    let out = command(root)
        .args(["fix", "--changed", "--unsafe-fixes"])
        .output()
        .unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains("HEAD"),
        "{error}"
    );
    assert_eq!(fs::read(head).unwrap(), before);
    assert_eq!(fs::read(root.join("hero.py")).unwrap(), b"# edit");
}

#[test]
fn since_writers_preserve_named_refs_and_symbolic_targets() {
    let repo = base();
    repo.git(&["branch", "release"]);
    repo.git(&["tag", "build"]);
    repo.git(&["symbolic-ref", "refs/heads/latest", "refs/heads/release"]);
    // Give HEAD a different commit so --since selects a real change.
    repo.write_files(&[("hero.py", b"breakpoint()\n")]);
    repo.git(&["add", "hero.py"]);
    repo.commit_fixture("debug");
    let dir = super::project();
    let linked = dir.path().join("linked");
    repo.git(&["worktree", "add", "--detach", linked.to_str().unwrap()]);
    for name in ["refs/bisect/good", "refs/rewritten/topic"] {
        git(&linked, &["update-ref", name, "HEAD~1"]);
    }
    let previous = repo.git(&["rev-parse", "HEAD~1"]);
    repo.git(&["branch", "history", "HEAD~1"]);
    repo.git(&["branch", "-f", "history", "HEAD"]);
    repo.git(&["update-ref", "ORIG_HEAD", "HEAD~1"]);
    for name in ["FETCH_HEAD", "MERGE_HEAD"] {
        let file = linked.join(git(&linked, &["rev-parse", "--git-path", name]).trim_end());
        fs::write(file, &previous).unwrap();
    }
    for (root, base, name) in [
        (repo.root(), "history@{1}", "logs/refs/heads/history"),
        (&linked, "history@{1}^0", "logs/refs/heads/history"),
        (repo.root(), "HEAD@{1}", "logs/HEAD"),
        (&linked, "main-worktree/HEAD@{1}", "logs/HEAD"),
        (repo.root(), "ORIG_HEAD", "ORIG_HEAD"),
        (&linked, "FETCH_HEAD^0", "FETCH_HEAD"),
        (&linked, "MERGE_HEAD", "MERGE_HEAD"),
        (&linked, "refs/bisect/good", "refs/bisect/good"),
        (&linked, "refs/rewritten/topic", "refs/rewritten/topic"),
        (repo.root(), "release", "refs/heads/release"),
        (&linked, "refs/heads/release", "refs/heads/release"),
        (&linked, "build^0", "refs/tags/build"),
        (repo.root(), "latest", "refs/heads/latest"),
        (repo.root(), "latest", "refs/heads/release"),
    ] {
        let owner = if base.starts_with("main-worktree/") {
            repo.root()
        } else {
            root
        };
        let file = owner.join(git(owner, &["rev-parse", "--git-path", name]).trim_end());
        let before = fs::read(&file).unwrap();
        let resolve = || git(root, &["rev-parse", "--verify", base]);
        let commit = resolve();
        assert_eq!(commit, previous);
        let alias = root.join("alias.log");
        fs::hard_link(&file, &alias).unwrap();
        let source = root.join("hero.py");
        fs::write(&source, "breakpoint()\n# working").unwrap();
        let check = ["check", "--since", base, "--shadow", "--format", "json"];
        let report = root.join("prior.log");
        fs::write(&report, "previous").unwrap();
        let events = root.join("events.log");
        for (output, baseline) in [
            ("alias.log", "new.log"),
            ("prior.log", file.to_str().unwrap()),
        ] {
            let out = command(root)
                .args(check)
                .args(["--output", output, "--write-baseline", baseline])
                .output()
                .unwrap();
            let error = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(2), "{base}: {error}");
            assert!(
                error.contains("reference") && error.contains("separate"),
                "{error}"
            );
            assert!(!error.contains(commit.trim()));
            assert_eq!(fs::read(&file).unwrap(), before);
            assert_eq!(resolve(), commit);
            assert_eq!(fs::read(&source).unwrap(), b"breakpoint()\n# working");
            assert_eq!(fs::read(&report).unwrap(), b"previous");
            assert!(!root.join("new.log").exists());
            assert!(!events.exists());
        }
        fs::remove_file(alias).unwrap();
        let result = run_json(root, &check, 0);
        assert_eq!(result["metrics"]["files_scanned"], 1);
        assert!(result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule_id"] == "smells/python-breakpoint"));
        assert_eq!(resolve(), commit);
        fs::remove_file(events).unwrap();
    }
}

#[test]
fn since_fix_preserves_worktree_private_reference_and_source() {
    let repo = base();
    let dir = super::project();
    let root = dir.path().join("linked");
    repo.git(&["worktree", "add", "--detach", root.to_str().unwrap()]);
    let name = "refs/worktree/release";
    git(&root, &["update-ref", name, "HEAD"]);
    let source = root.join("hero.py");
    fs::write(&source, "# edit").unwrap();
    git(&root, &["add", "hero.py"]);
    super::commit_fixture(
        &|args| {
            git(&root, args);
        },
        "edit",
    );
    let file = root.join(git(&root, &["rev-parse", "--git-path", name]).trim_end());
    let before = fs::read(&file).unwrap();
    let events = root.join("events.log");
    fs::hard_link(&file, &events).unwrap();
    let args = ["fix", "--since", name, "--unsafe-fixes"];
    let out = command(&root).args(args).output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains("reference"),
        "{error}"
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read(&source).unwrap(), b"# edit");
    fs::remove_file(events).unwrap();
    super::run(&root, &args, 0);
    assert_eq!(fs::read(&source).unwrap(), b"# edit\n");
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn linked_since_fix_preserves_local_head_and_private_reflogs() {
    let repo = base();
    let dir = super::project();
    let root = dir.path().join("linked");
    repo.git(&["worktree", "add", "--detach", root.to_str().unwrap()]);
    let name = "refs/worktree/history";
    git(&root, &["update-ref", "--create-reflog", name, "HEAD"]);
    let previous = git(&root, &["rev-parse", "HEAD"]);
    let source = root.join("hero.py");
    fs::write(&source, "# edit").unwrap();
    git(&root, &["add", "hero.py"]);
    super::commit_fixture(
        &|args| {
            git(&root, args);
        },
        "edit",
    );
    git(&root, &["update-ref", name, "HEAD"]);
    let events = root.join("events.log");
    for (expr, log) in [
        ("HEAD@{1}", "logs/HEAD"),
        ("refs/worktree/history@{1}", "logs/refs/worktree/history"),
    ] {
        let resolve = || git(&root, &["rev-parse", "--verify", expr]);
        assert_eq!(resolve(), previous);
        let file = root.join(git(&root, &["rev-parse", "--git-path", log]).trim_end());
        let before = fs::read(&file).unwrap();
        fs::hard_link(&file, &events).unwrap();
        let out = command(&root)
            .args(["fix", "--since", expr, "--unsafe-fixes"])
            .output()
            .unwrap();
        let error = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(2), "{expr}: {error}");
        assert!(
            error.contains("telemetry") && error.contains("reference"),
            "{error}"
        );
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(resolve(), previous);
        assert_eq!(fs::read(&source).unwrap(), b"# edit");
        fs::remove_file(&events).unwrap();
    }
    super::run(&root, &["fix", "--since", "HEAD@{1}", "--unsafe-fixes"], 0);
    assert_eq!(fs::read(source).unwrap(), b"# edit\n");
}

#[test]
fn since_preserves_another_linked_worktrees_head_and_history() {
    let repo = base();
    let tmp = super::project();
    let peer = tmp.path().join("peer");
    repo.git(&["worktree", "add", "--detach", peer.to_str().unwrap()]);
    let previous = repo.git(&["rev-parse", "HEAD"]);
    repo.write_files(&[("hero.py", b"breakpoint()\n")]);
    repo.git(&["add", "hero.py"]);
    repo.commit_fixture("edit");
    git(&peer, &["checkout", "--detach", "main"]);
    let caller = tmp.path().join("caller");
    repo.git(&["worktree", "add", "--detach", caller.to_str().unwrap()]);
    for root in [repo.root(), caller.as_path()] {
        protect_other_checkout(root, &peer, "worktrees/peer/HEAD@{1}", "HEAD", &previous);
    }
}

#[test]
fn since_preserves_nested_private_refs_and_logs_in_their_own_checkout() {
    let repo = base();
    let tmp = super::project();
    let peer = tmp.path().join("peer");
    let caller = tmp.path().join("caller");
    let previous = repo.git(&["rev-parse", "HEAD"]);
    repo.write_files(&[("hero.py", b"breakpoint()\n")]);
    repo.git(&["add", "hero.py"]);
    repo.commit_fixture("edit");
    for linked in [&peer, &caller] {
        repo.git(&["worktree", "add", "--detach", linked.to_str().unwrap()]);
    }
    for (root, owner, selector, namespace) in [
        (repo.root(), peer.as_path(), "worktrees/peer", "worktree"),
        (
            caller.as_path(),
            peer.as_path(),
            "worktrees/peer",
            "rewritten",
        ),
        (caller.as_path(), repo.root(), "main-worktree", "bisect"),
    ] {
        let name = format!("refs/{namespace}/team/release");
        git(owner, &["update-ref", "--create-reflog", &name, "HEAD~1"]);
        git(owner, &["update-ref", &name, "HEAD"]);
        // The same local name has no previous entry.
        git(root, &["update-ref", &name, "HEAD"]);
        protect_other_checkout(
            root,
            owner,
            &format!("{selector}/{name}@{{1}}"),
            &name,
            &previous,
        );
    }
}

fn protect_other_checkout(root: &Path, owner: &Path, expr: &str, name: &str, previous: &str) {
    let check = ["check", "--since", expr, "--shadow", "--format", "json"];
    let resolve = || git(root, &["rev-parse", "--verify", expr]);
    assert_eq!(resolve(), previous);
    let events = root.join("events.log");
    let report = root.join("prior.log");
    fs::write(&report, "previous").expect("seed previous report");
    for name in [&format!("logs/{name}"), name] {
        let file = owner.join(git(owner, &["rev-parse", "--git-path", name]).trim_end());
        let bytes = fs::read(&file).expect("read original reference");
        let alias = root.join("alias.log");
        fs::hard_link(&file, &alias).expect("link reference alias");
        for (output, baseline) in [
            ("alias.log", "new.log"),
            ("prior.log", file.to_str().expect("UTF-8 fixture path")),
        ] {
            let out = command(root)
                .args(check)
                .args(["--output", output, "--write-baseline", baseline])
                .output()
                .expect("run comparison");
            let error = String::from_utf8(out.stderr).expect("UTF-8 diagnostic");
            assert_eq!(out.status.code(), Some(2), "{name}: {error}");
            assert!(
                error.contains("reference") && error.contains("separate"),
                "{error}"
            );
            assert_eq!(fs::read(&file).expect("read protected reference"), bytes);
            assert_eq!(resolve(), previous);
            assert_eq!(
                fs::read(&report).expect("read previous report"),
                b"previous"
            );
            assert!(!events.exists() && !root.join("new.log").exists());
        }
        fs::remove_file(alias).expect("remove alias");
    }
    let result = run_json(root, &check, 0);
    assert_eq!(result["metrics"]["files_scanned"], 1);
    assert_eq!(
        result["diagnostics"][0]["rule_id"],
        "smells/python-breakpoint"
    );
    assert_eq!(resolve(), previous);
    fs::remove_file(events).expect("remove telemetry");
}
