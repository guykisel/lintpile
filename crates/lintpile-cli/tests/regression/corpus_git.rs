use std::fs;
use std::path::{Path, PathBuf};

use super::{command, fixture_command, tempdir, TempDir};

fn git(root: &Path, args: &[&str]) -> String {
    let out = fixture_command(root, "git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("no-global"))
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .expect("run fixture Git");
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout)
        .expect("read Git output")
        .trim()
        .to_owned()
}

struct Fixture {
    root: TempDir,
    caller: PathBuf,
    sample: PathBuf,
    first: String,
}

impl Fixture {
    fn new() -> Self {
        let root = tempdir().expect("temporary repository root");
        let dir = root.path();
        git(dir, &["init", "--template=", "source"]);
        let source = dir.join("source");
        for text in ["one", "two"] {
            fs::write(source.join("file.txt"), text).expect("write revision");
            fs::write(source.join("notes.txt"), "clean").expect("write notes");
            git(&source, &["add", "file.txt", "notes.txt"]);
            git(&source, &["commit", "-m", text]);
        }
        let first = git(&source, &["rev-parse", "HEAD~1"]);
        git(dir, &["clone", "--template=", "source", "parent"]);
        git(
            &dir.join("parent"),
            &["worktree", "add", "--detach", "../caller"],
        );
        let caller = dir.join("caller");
        let sample = caller.join("cache/sample");
        fs::write(caller.join("lintpile.toml"), "[workspace]\nvcs='none'\n")
            .expect("configure caller");
        Self {
            root,
            caller,
            sample,
            first,
        }
    }

    fn run(&self, inherited: bool, code: i32) {
        self.run_from(
            &self.root.path().join("source").display().to_string(),
            inherited,
            code,
        );
    }

    fn run_from(&self, source: &str, inherited: bool, code: i32) {
        let root = self.root.path();
        let manifest = root.join("cases.toml");
        fs::write(
            &manifest,
            format!(
                "cache_dir='{}'\n[[targets]]\nkind='git'\nname='sample'\nurl='{}'\nrev='{}'\n",
                self.caller.join("cache").display(),
                source,
                self.first
            ),
        )
        .expect("write corpus manifest");
        let meta = PathBuf::from(git(&self.caller, &["rev-parse", "--absolute-git-dir"]));
        let common = root.join("parent/.git");
        let snapshot = || {
            let files = [
                meta.join("HEAD"),
                meta.join("FETCH_HEAD"),
                meta.join("index"),
                common.join("config"),
                common.join("FETCH_HEAD"),
                self.caller.join("file.txt"),
                self.caller.join("notes.txt"),
            ];
            (
                git(&self.caller, &["show-ref", "--head"]),
                files.map(|f| fs::read(f).ok()),
            )
        };
        let before = snapshot();
        assert!(before.1[0].is_some() && before.1[2].is_some());
        let mut cli = command(&self.caller);
        cli.env("GIT_CONFIG_GLOBAL", root.join("no-global"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file");
        if inherited {
            cli.env("GIT_DIR", &meta)
                .env("GIT_WORK_TREE", &self.caller)
                .env("GIT_INDEX_FILE", meta.join("index"))
                .env("GIT_COMMON_DIR", &common)
                .env("GIT_OBJECT_DIRECTORY", common.join("objects"))
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "core.worktree")
                .env("GIT_CONFIG_VALUE_0", &self.caller);
        }
        let out = cli
            .args(["corpus", "--manifest"])
            .arg(manifest)
            .output()
            .expect("run corpus command");
        assert_eq!(before, snapshot(), "caller changed");
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        if code == 0 {
            assert_eq!(git(&self.sample, &["rev-parse", "HEAD"]), self.first);
            assert_eq!(
                fs::read(self.sample.join("file.txt")).expect("read pinned sample"),
                b"one"
            );
        }
    }
}

#[test]
fn incomplete_cache_never_discovers_parent() {
    let f = Fixture::new();
    fs::create_dir_all(&f.sample).unwrap();
    f.run(false, 2);
    fs::create_dir(f.sample.join(".git")).unwrap();
    f.run(false, 2);
}

#[test]
fn inherited_git_paths_cannot_redirect_clone_fetch_or_checkout() {
    let f = Fixture::new();
    fs::write(f.caller.join("notes.txt"), "staged").unwrap();
    git(&f.caller, &["add", "notes.txt"]);
    fs::write(f.caller.join("notes.txt"), "unstaged").unwrap();
    f.run(true, 0);
    assert!(!f.sample.join(".git/FETCH_HEAD").exists());
    git(&f.sample, &["checkout", "--detach", "origin/HEAD"]);
    f.run(true, 0);
    f.run(false, 0);
}

#[test]
fn refuse_wrong_source_redirected_worktree_and_local_changes_before_fetch() {
    let f = Fixture::new();
    git(
        f.root.path(),
        &["clone", "--template=", "source", "caller/cache/sample"],
    );
    let pin = f.sample.join(".git/refs/lintpile/corpus");
    let refuse = || {
        f.run(false, 2);
        assert!(!pin.exists());
        assert_eq!(fs::read(f.sample.join("file.txt")).unwrap(), b"two");
    };
    let origin = git(&f.sample, &["remote", "get-url", "origin"]);
    git(&f.sample, &["remote", "set-url", "origin", "wrong"]);
    refuse();
    git(&f.sample, &["remote", "set-url", "origin", &origin]);
    git(&f.sample, &["config", "core.worktree", "../../.."]);
    refuse();
    git(&f.sample, &["config", "--unset", "core.worktree"]);
    let extra = f.sample.join("extra");
    fs::write(&extra, "local").unwrap();
    refuse();
    fs::create_dir_all(f.sample.join(".git/info")).unwrap();
    fs::write(f.sample.join(".git/info/exclude"), "extra\n").unwrap();
    refuse();
    fs::remove_file(extra).unwrap();
    let notes = f.sample.join("notes.txt");
    fs::write(&notes, "edit").unwrap();
    refuse();
    git(&f.sample, &["add", "notes.txt"]);
    refuse();
    assert_eq!(fs::read(notes).unwrap(), b"edit");
}

#[test]
fn interrupted_clone_and_linked_checkout_are_not_repaired_in_place() {
    let f = Fixture::new();
    git(
        f.root.path(),
        &[
            "clone",
            "--template=",
            "--no-checkout",
            "source",
            "caller/cache/sample",
        ],
    );
    f.run(true, 2);
    assert!(!f.sample.join(".git/index").exists());
    fs::rename(&f.sample, f.root.path().join("interrupted")).unwrap();
    git(&f.caller, &["worktree", "add", "--detach", "cache/sample"]);
    f.run(false, 2);
    assert_eq!(fs::read(f.sample.join("file.txt")).unwrap(), b"two");
}

#[cfg(any(unix, windows))]
#[test]
fn linked_sample_directory_cannot_redirect_checkout() {
    let f = Fixture::new();
    git(
        f.root.path(),
        &["clone", "--template=", "source", "elsewhere"],
    );
    let elsewhere = f.root.path().join("elsewhere");
    fs::create_dir(f.caller.join("cache")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, &f.sample).unwrap();
    #[cfg(windows)]
    assert!(fixture_command(&f.caller, "cmd")
        .args(["/d", "/c", "mklink", "/J", "cache\\sample", "..\\elsewhere"])
        .status()
        .unwrap()
        .success());
    assert_eq!(
        f.sample.canonicalize().unwrap(),
        elsewhere.canonicalize().unwrap()
    );
    f.run(false, 2);
    assert_eq!(fs::read(elsewhere.join("file.txt")).unwrap(), b"two");
}

#[test]
fn failed_fetch_does_not_fall_back_to_a_local_revision() {
    let mut f = Fixture::new();
    let root = f.root.path();
    let path = root.join("source").display().to_string().replace('\\', "/");
    let url = format!("file:///{}", path.trim_start_matches('/'));
    f.run_from(&url, false, 0);
    f.first = git(&root.join("source"), &["rev-parse", "HEAD"]);
    fs::rename(root.join("source"), root.join("offline")).unwrap();
    f.run_from(&url, false, 2);
    assert_eq!(fs::read(f.sample.join("file.txt")).unwrap(), b"one");
}

#[test]
fn isolating_repository_paths_preserves_transport_restrictions() {
    let f = Fixture::new();
    f.run(false, 0);
    git(&f.sample, &["checkout", "--detach", "origin/HEAD"]);
    let out = command(&f.caller)
        .args(["corpus", "--manifest"])
        .arg(f.root.path().join("cases.toml"))
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", f.root.path().join("no-global"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("git fetch failed"));
    assert_eq!(fs::read(f.sample.join("file.txt")).unwrap(), b"two");
}
