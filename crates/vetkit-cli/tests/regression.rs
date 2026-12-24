//! End-to-end contracts for the default umbrella binary.
#![cfg(all(feature = "files", feature = "yaml"))]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::{tempdir, TempDir};

fn project() -> TempDir {
    let dir = tempdir().expect("temporary project");
    fs::write(
        dir.path().join("vetkit.toml"),
        "[workspace]\ncache_dir = '.cache'\n[policy]\nfail_on_categories = []\n",
    )
    .expect("write project configuration");
    dir
}

// Git hooks export repository paths that would redirect fixture commands to the parent checkout.
fn fixture_command(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES");
    command
}

fn run(root: &Path, args: &[&str], code: i32) -> String {
    let output = command(root).args(args).output().expect("run vetkit");
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 report")
}

fn command(root: &Path) -> Command {
    let mut cmd = fixture_command(root, env!("CARGO_BIN_EXE_vetkit"));
    cmd.env_remove("VETKIT_CONFIG")
        .env_remove("VETKIT_RULE_DIRS");
    cmd
}

#[test]
fn negative_rule_fixtures_require_known_rules_and_target_lines() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let fixture = root.join("rules/case.py");
    for (source, code) in [
        ("# ok: smells/missing-example\npass\n", 1),
        ("# ok: smells/python-breakpoint\n", 1),
        ("# ok: smells/python-breakpoint\npass\n", 0),
    ] {
        fs::write(&fixture, source).unwrap();
        run(root, &["test-rules"], code);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_workspace_checks_real_modes_links_and_case_collisions() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let dir = project();
    let root = dir.path();
    let path = root.join("Icon.txt");
    fs::write(&path, "first\n").unwrap();
    fs::write(root.join("icon.txt"), "second\n").unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        b"first\n",
        "use a case-sensitive temp directory"
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    symlink("missing.txt", root.join("broken.txt")).unwrap();
    let check = || {
        let report = run(root, &["check", "--format", "agent", "--shadow"], 0);
        let json: Value = serde_json::from_str(&report).unwrap();
        for id in [
            "files/cross-platform-path",
            "files/valid-symlinks",
            "files/no-unexpected-executable",
        ] {
            assert!(
                json["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|f| f["rule_id"] == id),
                "{report}"
            );
        }
    };
    check();
    check();
    assert_eq!(
        fs::read_link(root.join("broken.txt")).unwrap(),
        Path::new("missing.txt")
    );
}

#[test]
fn project_context_respects_vcs_and_engine_overrides() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join(".git"), "gitdir: ../example\n").unwrap();
    let game = root.join("Game");
    fs::create_dir(&game).unwrap();
    fs::write(game.join(".team-p4"), "").unwrap();
    fs::write(game.join("vetkit.toml"), "").unwrap();
    fs::write(game.join("Game.uproject"), r#"{"EngineAssociation":"5.6","TargetPlatforms":["Linux","Win64"],"Plugins":[{"SupportedTargetPlatforms":["Android"]}]}"#).unwrap();
    let context = || {
        let output = fixture_command(&game, env!("CARGO_BIN_EXE_vetkit"))
            .env("P4CONFIG", ".team-p4")
            .arg("context")
            .output()
            .expect("read context");
        assert!(output.status.success());
        serde_json::from_slice::<Value>(&output.stdout).expect("JSON context")
    };
    let detected = context();
    assert_eq!(detected["host_os"], std::env::consts::OS);
    assert_eq!(detected["vcs"], "perforce");
    assert_eq!(detected["targets"]["unreal"], "5.6");
    assert_eq!(
        detected["project"]["target_platforms"],
        serde_json::json!(["Linux", "Win64"])
    );
    fs::write(
        game.join("vetkit.toml"),
        "[workspace]\nvcs = 'git'\n[targets]\nUnreal = '5.4'\n",
    )
    .unwrap();
    let explicit = context();
    assert_eq!(explicit["vcs"], "git");
    assert_eq!(explicit["targets"], serde_json::json!({"Unreal":"5.4"}));
    fs::write(
        game.join("vetkit.toml"),
        "[workspace]\ndetect_targets = false\n",
    )
    .unwrap();
    assert_eq!(context()["targets"], serde_json::json!({}));
}

#[test]
fn inferred_engine_changes_invalidate_cached_rule_gates() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("sample.cpp"), "#include \"Engine.h\"\n").unwrap();
    let reports_include = || {
        run(root, &["check", "sample.cpp", "--format", "agent"], 0)
            .contains("unreal/cpp-include-engine-h")
    };
    assert!(!reports_include());
    let descriptor = root.join("Game.uproject");
    fs::write(&descriptor, r#"{"EngineAssociation":"5.5"}"#).unwrap();
    assert!(reports_include());
    assert!(reports_include());
    fs::write(&descriptor, r#"{"EngineAssociation":"4.27"}"#).unwrap();
    assert!(!reports_include());
}

#[test]
fn engine_versions_require_unambiguous_evidence() {
    let dir = project();
    let root = dir.path();
    let context = || serde_json::from_str::<Value>(&run(root, &["context"], 0)).expect("context");
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    fs::write(
        root.join("Engine/Build/Build.version"),
        r#"{"MajorVersion":5,"MinorVersion":7,"PatchVersion":1}"#,
    )
    .unwrap();
    fs::write(root.join("Game.uproject"), "{}").unwrap();
    assert_eq!(context()["targets"]["unreal"], "5.7.1");
    for descriptor in [r#"{"EngineAssociation":"{custom}"}"#, "broken"] {
        fs::write(root.join("Game.uproject"), descriptor).unwrap();
        assert!(context()["targets"]["unreal"].is_null());
    }
    fs::write(
        root.join("Other.uproject"),
        r#"{"EngineAssociation":"5.3"}"#,
    )
    .unwrap();
    assert!(context()["targets"]["unreal"].is_null());
    fs::create_dir(root.join("ProjectSettings")).unwrap();
    fs::write(
        root.join("ProjectSettings/ProjectVersion.txt"),
        "m_EditorVersion: 6000.0.52f1\n",
    )
    .unwrap();
    fs::write(
        root.join("project.godot"),
        "config_version=5\nconfig/features=PackedStringArray(\"4.7\", \"GL Compatibility\")\n",
    )
    .unwrap();
    assert_eq!(
        context()["targets"],
        serde_json::json!({"unity":"6000.0.52","godot":"4.7"})
    );
}

#[test]
fn extensionless_python_and_sibling_names() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("script"),
        "#!/usr/bin/env -S python3.12 -u\nbreakpoint()\n",
    )
    .unwrap();
    let report = run(root, &["check", "script"], 1);
    assert!(report.contains("smells/python-breakpoint"));
    let source = concat!(
        // Construct the intentional transposition without adding a dictionary exception.
        "fn load_orbital() {}\nfn load_ori",
        "btal() {}\nfn load_orbitals() {}\n",
        "fn test_glob() {}\nfn test_iglob() {}\n",
        "fn render_mesh() {}\nfn rendder_mesh() {}\n",
        "mod other { fn load_orbbital() {} }\n"
    );
    fs::write(root.join("main.rs"), source).unwrap();
    let report = run(root, &["check", "main.rs", "--format", "agent"], 0);
    let json: Value = serde_json::from_str(&report).unwrap();
    let names: Vec<_> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["rule_id"] == "smells/similar-function-names")
        .collect();
    assert_eq!(names.len(), 2, "{report}");
    assert_eq!(names[0]["confidence"], "low");
    assert!(names[0]["fix"].is_null());
    assert_eq!(names[0]["related"][0]["file"], "main.rs");
}

#[cfg(feature = "arch")]
#[test]
fn cargo_aliases_cannot_hide_boundary_edges() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[[linters.arch.boundaries]]\nfrom = 'core'\nforbid = ['gui']\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='core'\n[build-dependencies]\nlocal = {package='gui',version='1'}\n",
    )
    .unwrap();
    let report = run(root, &["check", "Cargo.toml"], 1);
    assert!(report.contains("arch/forbidden-dependency"));
}

#[test]
fn corpus_controls_reject_missing_findings_unknown_rules_and_incomplete_inputs() {
    let dir = project();
    let root = dir.path();
    let sample = root.join("cases");
    fs::create_dir(&sample).unwrap();
    let source = sample.join("example.py");
    fs::write(&source, "breakpoint()\n").unwrap();
    let check = |files: usize, rule: &str, count: usize, code| {
        let manifest = format!(
            "[[targets]]\nname='cases'\nkind='local'\npath='cases'\n[targets.expect]\nfiles={files}\n[targets.expect.rules]\n'{rule}'={count}\n"
        );
        fs::write(root.join("cases.toml"), manifest).expect("write corpus controls");
        run(root, &["corpus", "--manifest", "cases.toml"], code);
    };
    let rule = "smells/python-breakpoint";
    check(1, rule, 1, 0);
    check(1, rule, 0, 2);
    check(1, "unknown/rule", 0, 2);
    check(2, rule, 1, 2);
    assert_eq!(fs::read_to_string(&source).unwrap(), "breakpoint()\n");
    fs::write(&source, "pass\n").unwrap();
    check(1, rule, 1, 2);
    check(1, rule, 0, 0);
    fs::write(
        root.join("vetkit.toml"),
        "[rules]\n'smells/python-breakpoint'='off'\n",
    )
    .unwrap();
    check(1, rule, 0, 2);
    run(
        root,
        &["corpus", "--manifest", "cases.toml", "--only", "absent"],
        2,
    );
}

#[test]
fn checked_in_schema() {
    let expected = include_str!("../../../schemas/vetkit.config.schema.json");
    assert_eq!(run(Path::new("."), &["schema"], 0), expected);
}

#[test]
fn suppressions_require_comments_during_check_and_fix() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    let literals = "msg = '# vetkit-ignore-file[*]'\nmore = '''\n# vetkit-ignore-file[*]\n'''\n";
    let ignored = "breakpoint()  # vetkit-ignore[smells/python-breakpoint]\n# vetkit-ignore-next-line[*]\nbreakpoint()\n";
    fs::write(&path, format!("{literals}{ignored}breakpoint()\n")).unwrap();
    let report = run(root, &["check", "main.py", "--format", "agent"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["findings"].as_array().unwrap().len(), 1);
    fs::write(&path, format!("{literals}{ignored}pass")).unwrap();
    run(root, &["fix", "main.py"], 0);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{literals}{ignored}pass\n")
    );
    fs::write(&path, "# vetkit-ignore-file[*]\nbreakpoint()\n").unwrap();
    run(root, &["check", "main.py"], 0);
}

#[test]
fn rust_raw_strings_and_block_comments_are_distinct() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.rs");
    let source = "const TEXT: &str = r#\"\n// vetkit-ignore-file[*]\n\"#;";
    fs::write(&path, source).unwrap();
    assert!(
        run(root, &["check", "main.rs", "--format", "agent"], 0).contains("files/final-newline")
    );
    fs::write(
        &path,
        format!("/*\n vetkit-ignore-file[files/final-newline]\n*/\n{source}"),
    )
    .unwrap();
    assert!(
        !run(root, &["check", "main.rs", "--format", "agent"], 0).contains("files/final-newline")
    );
}

fn init_git(root: &Path) -> impl Fn(&[&str]) + '_ {
    let git = move |args: &[&str]| {
        assert!(fixture_command(root, "git")
            .args(args)
            .status()
            .expect("run Git in temporary project")
            .success());
    };
    git(&["init", "-q"]);
    git(&["config", "core.autocrlf", "false"]);
    git
}

#[cfg(feature = "arch")]
#[test]
fn selecting_a_dependency_target_includes_its_boundary_violation() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[[linters.arch.boundaries]]\nfrom = 'A'\nforbid = ['B']\n",
    )
    .unwrap();
    fs::write(
        root.join("A.asmdef"),
        "{\"name\":\"A\",\"references\":[\"B\"]}\n",
    )
    .unwrap();
    fs::write(root.join("B.asmdef"), "{\"name\":\"B\"}\n").unwrap();
    let report = run(root, &["check", "B.asmdef", "--format", "agent"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["findings"][0]["rule_id"], "arch/forbidden-dependency");
    assert_eq!(json["findings"][0]["related"][0]["file"], "B.asmdef");
}

#[cfg(feature = "arch")]
#[test]
fn scoped_cycles_use_unchanged_manifests_and_filter_unrelated_findings() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    for (name, dep) in [("A", "B"), ("B", "X"), ("C", "D"), ("D", "C")] {
        fs::write(
            root.join(format!("{name}.asmdef")),
            format!("{{\"name\":\"{name}\",\"references\":[\"{dep}\"]}}\n"),
        )
        .unwrap();
    }
    git(&["add", "*.asmdef", "vetkit.toml"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::write(
        root.join("B.asmdef"),
        "{\"name\":\"B\",\"references\":[\"A\"]}\n",
    )
    .unwrap();
    let full = run(root, &["check", "--no-cache"], 1);
    assert_eq!(
        full.matches("circular dependency cycle detected").count(),
        2,
        "{full}"
    );
    let check = |scope| {
        let report = run(root, &["check", scope, "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["findings"].as_array().unwrap().len(), 1, "{report}");
        assert_eq!(json["findings"][0]["file"], "A.asmdef");
        assert_eq!(json["summary"]["files_scanned"], 1, "{report}");
        assert!(report.contains("arch/no-circular-dependencies"));
    };
    check("B.asmdef");
    check("B.asmdef");
    check("--changed");
    git(&["add", "B.asmdef"]);
    fs::write(root.join("A.asmdef"), "{\"name\":\"A\"}\n").unwrap();
    check("--staged");
    run(root, &["check", "B.asmdef"], 0);
}

#[test]
fn check_staged_reads_index_including_snippets() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let name = "partial staged.py";
    let path = root.join(name);
    fs::write(&path, "breakpoint()\n").unwrap();
    git(&["add", "--", name]);
    fs::write(&path, "pass\n").unwrap();
    let check = || {
        let report = run(root, &["check", "--staged", "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["findings"][0]["snippet"], "breakpoint()");
        assert_eq!(json["findings"][0]["file"], name);
    };
    check();
    run(root, &["fix", "--staged"], 2);
    run(root, &["check", "--staged", name], 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), "pass\n");
    fs::remove_file(path).unwrap();
    check();
}

#[test]
fn baseline_counts_duplicate_findings_and_loads_v1() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    fs::write(&path, "breakpoint()\n").unwrap();
    run(
        root,
        &["check", "main.py", "--write-baseline", "base.json"],
        1,
    );
    let args = [
        "check",
        "main.py",
        "--baseline",
        "base.json",
        "--format",
        "agent",
    ];
    run(root, &args, 0);
    fs::write(&path, "breakpoint()\nbreakpoint()\n").unwrap();
    let result: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(result["findings"].as_array().unwrap().len(), 1);
    assert_eq!(result["findings"][0]["line"], 2);
    let fingerprint = &result["findings"][0]["fingerprint"];
    let old = serde_json::json!({"version":1,"fingerprints":[fingerprint]});
    fs::write(root.join("base.json"), old.to_string()).unwrap();
    run(root, &args, 1);
}

fn rule(name: &str, pattern: &str, fix: &str) -> String {
    format!("id: test/{name}\nlanguage: Python\nseverity: error\nmessage: test\nrule:\n  pattern: '{pattern}'\nfix: '{fix}'\nvetkit:\n  safety: safe\n")
}

#[test]
fn rule_sources_are_additive_and_ordered() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("config")).unwrap();
    fs::write(
        root.join("config/team.toml"),
        "[linters.yaml]\nrule_dirs = ['base']\n",
    )
    .unwrap();
    for name in ["config/base", "first", "second", "cli", "last"] {
        fs::create_dir(root.join(name)).unwrap();
        let id = name.rsplit('/').next().unwrap();
        let local = rule(id, "other($A)", "pass");
        let shared = rule("shared", "other($A)", "pass")
            .replace("message: test", &format!("message: from-{id}"));
        fs::write(
            root.join(name).join("rules.yaml"),
            format!("{local}---\n{shared}"),
        )
        .unwrap();
    }
    let list = |args: &[&str]| {
        let output = command(root)
            .env("VETKIT_CONFIG", "config/team.toml")
            .env(
                "VETKIT_RULE_DIRS",
                std::env::join_paths(["first", "second"]).unwrap(),
            )
            .arg("rules")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let env = list(&[]);
    for expected in [
        "test/base",
        "test/first",
        "test/second",
        "from-second",
        "smells/python-empty-except",
    ] {
        assert!(env.contains(expected), "{expected}");
    }
    assert!(!list(&["--config", "vetkit.toml"]).contains("test/base"));
    let cli = list(&[
        "--rule-dir",
        "cli",
        "--rule-dir",
        "last",
        "--no-builtin-rules",
    ]);
    assert!(cli.contains("test/cli") && cli.contains("from-last"));
    assert!(!cli.contains("smells/python-empty-except"));
    let files = list(&[
        "--rule",
        "first/rules.yaml",
        "--rule",
        "cli/rules.yaml",
        "--rule-dir",
        "last",
    ]);
    assert!(files.contains("from-cli"));
}

#[test]
fn explicit_yaml_file_is_isolated_and_invalidates_cache() {
    let dir = project();
    let root = dir.path();
    let src = root.join("main.py");
    let file = root.join("one.yml");
    fs::write(&src, "report(1)\n").unwrap();
    fs::write(root.join("broken.yaml"), "invalid").unwrap();
    let args = ["check", "main.py", "--rule", "one.yml"];
    run(root, &args, 2);
    fs::write(&file, rule("one", "other($A)", "pass")).unwrap();
    run(root, &args, 0);
    fs::write(&file, rule("one", "report($A)", "pass")).unwrap();
    run(root, &args, 1);
    run(
        root,
        &["--rule", "one.yml", "check", "main.py", "--no-cache"],
        1,
    );
    run(root, &["check", "main.py"], 0);
    run(root, &["fix", "--rule-dir", "missing"], 2);
    run(root, &["rules", "--rule", "main.py"], 2);
    run(root, &["rules", "--rule-dir", "one.yml"], 2);
    let output = command(root)
        .env("VETKIT_RULE_DIRS", "missing")
        .arg("rules")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("VETKIT_RULE_DIRS"));
    assert_eq!(fs::read_to_string(src).unwrap(), "report(1)\n");
}

#[test]
fn rule_edits_and_deletions_invalidate_cache() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/test.yaml");
    let args = ["check", "main.py"];
    fs::write(root.join("main.py"), "report(1)\n").unwrap();
    fs::write(&path, rule("test", "other($A)", "pass")).unwrap();
    run(root, &args, 0);
    fs::write(&path, rule("test", "report($A)", "pass")).unwrap();
    run(root, &args, 1);
    run(root, &["check", "main.py", "--no-cache"], 1);
    fs::remove_file(path).unwrap();
    run(root, &args, 0);
}

#[test]
fn oscillation_and_syntax_errors_never_reach_disk() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/test.yaml");
    let src = root.join("main.py");
    let original = "report(1)\n";
    fs::write(&src, original).unwrap();
    let first = rule("a", "report($A)", "other($A)");
    let second = rule("b", "other($A)", "report($A)");
    for yaml in [
        format!("{first}---\n{second}"),
        rule("bad", "report($A)", "x = )"),
    ] {
        fs::write(&path, yaml).unwrap();
        run(root, &["fix", "main.py"], 2);
        assert_eq!(fs::read_to_string(&src).unwrap(), original);
    }
}

#[test]
fn default_fix_preserves_multiline_literals_and_debug_expressions() {
    let dir = project();
    let root = dir.path();
    for (name, original) in [
        (
            "main.py",
            "msg = \"\"\"first  \nsecond\"\"\"\nx = breakpoint()\n",
        ),
        (
            "main.rs",
            "fn main(){let pair=dbg!(1,2);let x=2 * dbg!(1 + 2);}\n",
        ),
        ("main.ts", "if (active) debugger; else go();\n"),
    ] {
        fs::write(root.join(name), original).unwrap();
        run(root, &["fix", name], 0);
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), original);
    }
}

#[test]
fn config_diamonds_are_valid_but_cycles_typos_and_invalid_metadata_fail() {
    let dir = project();
    let root = dir.path();
    let config = root.join("vetkit.toml");
    fs::write(&config, "extends = ['a.toml','b.toml']\n").unwrap();
    for name in ["a.toml", "b.toml"] {
        fs::write(root.join(name), "extends = ['base.toml']\n").unwrap();
    }
    fs::write(root.join("base.toml"), "").unwrap();
    run(root, &["rules"], 0);
    fs::write(root.join("base.toml"), "extends = ['./a.toml']\n").unwrap();
    run(root, &["rules"], 2);
    fs::write(&config, "[policy]\nunknown_field = true\n").unwrap();
    run(root, &["rules"], 2);
    fs::write(&config, "").unwrap();
    run(root, &["test-rules", "missing"], 2);
    run(root, &["check", "missing.py"], 2);
    fs::create_dir(root.join("rules")).unwrap();
    let bad = rule("bad", "report($A)", "pass") + "  confidence: invalid\n";
    fs::write(root.join("rules/bad.yaml"), bad).unwrap();
    run(root, &["rules"], 2);
}
