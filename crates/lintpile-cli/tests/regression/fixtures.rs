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

/// Add root files to a fresh CLI project. A supplied lintpile.toml replaces the default.
#[track_caller]
pub(super) fn project_with(files: &[(&str, &str)]) -> TempDir {
    let dir = project();
    for &(name, contents) in files {
        assert_eq!(
            Path::new(name).file_name(),
            Some(std::ffi::OsStr::new(name))
        );
        fs::write(dir.path().join(name), contents).expect("write project fixture");
    }
    dir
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
    serde_json::from_str(&run(root, args, code)).expect("CLI JSON report")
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

pub(super) fn command(root: &Path) -> Command {
    fixture_command(root, env!("CARGO_BIN_EXE_lintpile"))
}

pub(super) fn init_git(root: &Path) -> impl Fn(&[&str]) + '_ {
    let git = move |args: &[&str]| {
        let status = fixture_command(root, "git")
            .args(args)
            .status()
            .expect("run Git in temporary project");
        assert!(status.success(), "git {args:?}: {status}");
    };
    git(&["init", "-q"]);
    git(&["config", "core.autocrlf", "false"]);
    git
}

// Commit only what the caller staged. An unexpectedly empty index must still fail.
pub(super) fn commit_fixture(git: &impl Fn(&[&str]), message: &str) {
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        message,
    ]);
}

pub(super) fn rule(name: &str, pattern: &str, fix: &str) -> String {
    format!("id: test/{name}\nlanguage: Python\nseverity: error\nmessage: test\nrule:\n  pattern: '{pattern}'\nfix: '{fix}'\nlintpile:\n  safety: safe\n")
}
