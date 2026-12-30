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
