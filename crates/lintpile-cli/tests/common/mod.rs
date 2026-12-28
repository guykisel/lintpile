//! Shared mechanics for CLI regressions. Inputs, staging and assertions belong to each scenario.
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::{tempdir, TempDir};

pub(super) fn project() -> TempDir {
    let dir = tempdir().expect("temporary project");
    fs::write(
        dir.path().join("lintpile.toml"),
        "[workspace]\ncache_dir = '.cache'\n[policy]\nfail_on_categories = []\n",
    )
    .expect("write project configuration");
    dir
}

/// A supplied lintpile.toml replaces the default. Never initialize Git implicitly here.
#[track_caller]
pub(super) fn project_with(files: &[(&str, impl AsRef<[u8]>)]) -> TempDir {
    let dir = project();
    write_files(dir.path(), files);
    dir
}

#[track_caller]
fn write_files(root: &Path, files: &[(&str, impl AsRef<[u8]>)]) {
    for (name, contents) in files {
        let path = Path::new(name);
        assert!(
            path.file_name().is_some()
                && path
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
            "expected a relative fixture path: {name}"
        );
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("fixture parent"))
            .expect("create fixture directory");
        fs::write(file, contents).expect("write project fixture");
    }
}

// Git hooks export repository paths that would redirect fixture commands to the parent checkout.
pub(super) fn tool_command(root: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(root)
        .env_remove("LINTPILE_CONFIG")
        .env_remove("LINTPILE_RULE_DIRS");
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
}

// Both Git and the CLI it supports must see the same isolated Git defaults.
// Keep the toolchain home for rustc, which may be a rustup proxy.
pub(super) fn fixture_command(root: &Path, program: &str) -> Command {
    let mut command = tool_command(root, program);
    let home = root.join(".git/fixture-home");
    command
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_CONFIG_HOME", &home)
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env(
            "GIT_CEILING_DIRECTORIES",
            root.parent().expect("fixture parent"),
        );
    command
}

#[track_caller]
pub(super) fn run(root: &Path, args: &[&str], code: i32) -> String {
    let output = command(root).args(args).output().expect("run lintpile");
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 report")
}

#[track_caller]
pub(super) fn run_json(root: &Path, args: &[&str], code: i32) -> Value {
    let stdout = run(root, args, code);
    serde_json::from_str(&stdout)
        .inspect_err(|_| eprintln!("invalid JSON from lintpile {args:?}:\n{stdout}"))
        .expect("parse CLI JSON report")
}

// Only for tests of findings. Policy and coverage tests need the complete report.
#[track_caller]
pub(super) fn shadow_diagnostics(root: &Path, args: &[&str]) -> Vec<Value> {
    let mut cmd = vec!["check", "--shadow", "--format", "json"];
    cmd.extend_from_slice(args);
    let mut report = run_json(root, &cmd, 0);
    std::mem::take(
        report["diagnostics"]
            .as_array_mut()
            .expect("diagnostics array"),
    )
}

// Run one sample through real discovery and compare rule locations, not totals.
// Keep expected owners independent of the selectors under test.
pub(super) type RouteCase<'a> = (&'a str, &'a [(&'a str, u64)]);

#[track_caller]
pub(super) fn assert_rule_routes(root: &Path, sample: &str, exit: i32, cases: &[RouteCase<'_>]) {
    let mut args = vec![
        "check",
        "--no-cache",
        "--require-source",
        "--format",
        "agent",
    ];
    for &(path, _) in cases {
        write_files(root, &[(path, sample)]);
        args.push(path);
    }
    let report = run_json(root, &args, exit);
    assert_eq!(report["summary"]["files_scanned"], cases.len(), "{report}");
    let mut expected = Vec::new();
    for &(path, hits) in cases {
        for &(rule, line) in hits {
            expected.push((path.to_owned(), rule, line));
        }
    }
    let mut actual = Vec::new();
    for finding in report["findings"].as_array().expect("agent findings") {
        let rule = finding["rule_id"].as_str().expect("finding rule ID");
        if expected.iter().any(|(_, id, _)| *id == rule) {
            let path = finding["file"]
                .as_str()
                .expect("finding file")
                .replace('\\', "/");
            actual.push((path, rule, finding["line"].as_u64().expect("finding line")));
        }
    }
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

pub(super) fn command(root: &Path) -> Command {
    fixture_command(root, env!("CARGO_BIN_EXE_lintpile"))
}

#[track_caller]
fn git_output(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = fixture_command(root, "git")
        .args(args)
        .output()
        .expect("run Git in temporary project");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    out.stdout
}

fn configure_git(root: &Path) {
    git_output(root, &["init", "-q", "-b", "main"]);
    git_output(root, &["config", "core.autocrlf", "false"]);
}

// Some scenarios need to exercise the same project before and after Git initialization.
pub(super) fn init_git(root: &Path) -> impl Fn(&[&str]) + '_ {
    configure_git(root);
    move |args| {
        git_output(root, args);
    }
}

// Commit only what the caller staged. An unexpectedly empty index must still fail.
pub(super) fn commit_fixture(git: &impl Fn(&[&str]), message: &str) {
    git(&commit_args(message));
}

fn commit_args(message: &str) -> [&str; 9] {
    [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        message,
    ]
}

/// For scenarios that need a Git repository from the start. The index starts empty.
pub(super) struct TestRepo {
    dir: TempDir,
}

impl TestRepo {
    #[track_caller]
    pub(super) fn new(files: &[(&str, &[u8])]) -> Self {
        let dir = project_with(files);
        configure_git(dir.path());
        Self { dir }
    }

    pub(super) fn root(&self) -> &Path {
        self.dir.path()
    }

    #[track_caller]
    pub(super) fn write_files(&self, files: &[(&str, &[u8])]) {
        write_files(self.root(), files);
    }

    #[track_caller]
    pub(super) fn git(&self, args: &[&str]) -> String {
        String::from_utf8(self.git_bytes(args)).expect("Git text output")
    }

    // Blobs need not be UTF-8, and checkout-index may apply line ending conversions.
    #[track_caller]
    pub(super) fn git_bytes(&self, args: &[&str]) -> Vec<u8> {
        git_output(self.root(), args)
    }

    #[track_caller]
    pub(super) fn commit_fixture(&self, message: &str) {
        self.git(&commit_args(message));
    }
}

pub(super) fn rule(name: &str, pattern: &str, fix: &str) -> String {
    format!("id: test/{name}\nlanguage: Python\nseverity: error\nmessage: test\nrule:\n  pattern: '{pattern}'\nfix: '{fix}'\nlintpile:\n  safety: safe\n")
}
