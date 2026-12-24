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
        .env_remove("VETKIT_CONFIG")
        .env_remove("VETKIT_RULE_DIRS");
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

fn run(root: &Path, args: &[&str], code: i32) -> String {
    let output = command(root).args(args).output().expect("run vetkit");
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 report")
}

fn command(root: &Path) -> Command {
    fixture_command(root, env!("CARGO_BIN_EXE_vetkit"))
}

#[cfg(windows)]
#[test]
fn absolute_scan_does_not_treat_the_drive_as_a_filename() {
    let dir = project();
    let input = tempdir().unwrap();
    let file = input.path().join("sample.txt");
    fs::write(&file, b"sample\n").unwrap();
    let path = input.path().to_str().unwrap();
    for mode in [vec!["--no-cache"], vec![], vec![]] {
        let mut args = vec!["check", "--format", "json", "--shadow"];
        args.extend(mode);
        args.push(path);
        let report = run(dir.path(), &args, 0);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["metrics"]["files_scanned"], 1, "{report}");
        assert!(
            !json["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| { d["rule_id"] == "files/cross-platform-path" }),
            "{report}"
        );
        assert_eq!(fs::read(&file).unwrap(), b"sample\n");
    }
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
        let output = command(&game)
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
    run(root, &["fix", "--unsafe-fixes", "main.py"], 0);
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

#[path = "regression/staged.rs"]
mod staged;

#[test]
fn filtered_checks_cannot_replace_or_create_baselines() {
    let dir = project();
    let root = dir.path();
    let approved = root.join("approved.json");
    fs::write(root.join("a.py"), b"breakpoint()\n").unwrap();
    let create = [
        "check",
        "a.py",
        "--shadow",
        "--write-baseline",
        "approved.json",
    ];
    run(root, &create, 0);
    let original = fs::read(&approved).unwrap();
    let snapshot: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(snapshot["fingerprints"].as_object().unwrap().len(), 1);
    run(root, &create, 0);
    assert_eq!(fs::read(&approved).unwrap(), original);

    for configured in [false, true] {
        let mut check = vec!["check", "a.py", "--format", "json"];
        if configured {
            fs::write(
                root.join("vetkit.toml"),
                "[workspace]\ncache_dir='.cache'\nbaseline='approved.json'\n",
            )
            .unwrap();
        } else {
            check.extend(["--baseline", "approved.json"]);
        }
        let report: Value = serde_json::from_str(&run(root, &check, 0)).unwrap();
        assert_eq!(report["metrics"]["diagnostics_baselined"], 1);
        for destination in ["approved.json", "fresh.json"] {
            for flags in [vec![], vec!["--shadow", "--no-cache"]] {
                let output = command(root)
                    .args(&check)
                    .args(flags)
                    .args(["--write-baseline", destination])
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(2), "{output:?}");
                let error = String::from_utf8(output.stderr).unwrap();
                assert!(
                    error.contains("--write-baseline") && error.contains("workspace.baseline"),
                    "{error}"
                );
                assert_eq!(fs::read(&approved).unwrap(), original);
                assert!(!root.join("fresh.json").exists());
            }
        }
    }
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

#[path = "regression/autofix.rs"]
mod autofix;

#[path = "regression/behavior.rs"]
mod behavior;

#[path = "regression/cache_parity.rs"]
mod cache_parity;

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

#[test]
fn fixture_annotations_cannot_supply_a_missing_literal_trigger() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n",
    )
    .unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/demo.yaml");
    let rule = "id: demo/debug\nlanguage: Python\nseverity: warning\nmessage: Check this call\nrule:\n  pattern: trace()\nvetkit:\n  triggers: [debug]\n";
    fs::write(&path, rule).unwrap();
    let fixture = "# ruleid: demo/debug\r\ntrace()\r\n# ok: demo/debug\r\nother()\r\n";
    fs::create_dir(root.join("tests")).unwrap();
    let source = root.join("tests/demo.py");
    fs::write(&source, fixture).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vetkit"))
        .current_dir(root)
        .args(["test-rules", "tests"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("demo.py:2: prefilter changed diagnostics for demo/debug"),
        "{error}"
    );
    fs::write(path, rule.replace("[debug]", "[trace]")).unwrap();
    run(root, &["test-rules", "tests"], 0);
    assert_eq!(fs::read_to_string(source).unwrap(), fixture);
}

#[test]
fn privacy_pack_omits_source_even_for_a_second_finding_on_the_line() {
    let dir = project();
    let root = dir.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/telemetry-privacy");
    for subdir in ["privacy-rules", "tests"] {
        fs::create_dir(root.join(subdir)).unwrap();
    }
    for file in [
        "vetkit.toml",
        "privacy-rules/csharp.yaml",
        "privacy-rules/python.yaml",
        "tests/Telemetry.cs",
        "tests/telemetry.py",
    ] {
        fs::copy(example.join(file), root.join(file)).unwrap();
    }
    run(root, &["test-rules", "tests"], 0);
    let audit = run(root, &["lint-rules", "tests", "--format", "json"], 0);
    let report: Value = serde_json::from_str(&audit).unwrap();
    assert_eq!(report["findings"], serde_json::json!([]), "{audit}");
    fs::write(root.join("tests/telemetry.py"), "").unwrap();
    fs::write(
        root.join("privacy-rules/other.yaml"),
        "id: audit/tag\nlanguage: Python\nseverity: warning\nmessage: Review tag\nrule:\n  pattern: $S.set_attribute($K, $V)\n",
    )
    .unwrap();
    let source = "span.set_attribute(\"PRIVATE_SENTINEL\", player.email)\n";
    let path = root.join("game.py");
    fs::write(&path, source).unwrap();
    for format in ["human", "agent", "json", "sarif", "github"] {
        let report = run(root, &["check", "--format", format], 0);
        assert!(
            report.contains("privacy/python-contact-attribute"),
            "{format}"
        );
        assert!(report.contains("audit/tag"), "{format}");
        assert!(!report.contains("PRIVATE_SENTINEL"), "{format}");
    }
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn oversized_source_has_independent_coverage_findings_and_policy() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=13\n[policy]\nfail_on_categories=[]\n",
    )
    .unwrap();
    fs::write(root.join("skip.py"), "#\nbreakpoint()\n").unwrap();
    fs::write(root.join("ok.png"), [0; 30]).unwrap();
    fs::write(root.join("exact.py"), "breakpoint()\n").unwrap();
    let agent = |args: &[&str], code| {
        let mut command = vec!["check", "--format", "agent"];
        command.extend_from_slice(args);
        serde_json::from_str::<Value>(&run(root, &command, code)).unwrap()
    };
    let report = agent(&["skip.py"], 0);
    assert_eq!(report["schema_version"], "vetkit.agent.v2");
    assert_eq!(report["summary"]["status"], "incomplete");
    assert_eq!(report["summary"]["enforcement"], "pass");
    assert_eq!(report["findings"], serde_json::json!([]));
    let strict = agent(&["skip.py", "--require-source"], 1);
    assert_eq!(strict["summary"]["enforcement"], "block");
    let shadow = agent(&["skip.py", "--require-source", "--shadow"], 0);
    assert_eq!(shadow["summary"]["enforcement"], "shadow");
    assert_eq!(shadow["summary"]["status"], "incomplete");
    let metadata = agent(&["ok.png", "--require-source"], 0);
    assert_eq!(metadata["summary"]["status"], "clean");
    let exact = agent(&["exact.py"], 1);
    assert_eq!(exact["summary"]["status"], "violations");
    let mixed = agent(&["skip.py", "exact.py", "--no-cache"], 1);
    assert_eq!(mixed["summary"]["status"], "incomplete");
    assert_eq!(mixed["findings"], exact["findings"]);
    let cached = agent(&["exact.py", "skip.py"], 1);
    assert_eq!(cached["findings"], mixed["findings"]);
    assert_eq!(
        cached["summary"]["source_coverage"],
        mixed["summary"]["source_coverage"]
    );
    let baseline = root.join("approved.json");
    fs::write(&baseline, "original").unwrap();
    fs::write(
        root.join("script"),
        "#!/usr/bin/env python3\nbreakpoint()\n",
    )
    .unwrap();
    let script = agent(&["script", "--require-source"], 1);
    assert_eq!(script["summary"]["status"], "incomplete");
    run(
        root,
        &["check", "script", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(fs::read_to_string(&baseline).unwrap(), "original");
    run(
        root,
        &["check", "skip.py", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(fs::read_to_string(baseline).unwrap(), "original");
}

#[test]
fn all_formats_report_source_gaps_on_warm_and_uncached_checks() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=12\n",
    )
    .unwrap();
    fs::write(root.join("test.py"), "breakpoint()\n").unwrap();
    for format in ["human", "github", "json", "sarif", "agent"] {
        for cached in [false, true] {
            let mut args = vec!["check", "test.py", "--require-source", "--format", format];
            if !cached {
                args.push("--no-cache");
            }
            let report = run(root, &args, 1);
            if matches!(format, "human" | "github") {
                assert!(report.contains("Incomplete source coverage"));
                assert!(!report.contains("no issues found"));
                continue;
            }
            let parsed: Value = serde_json::from_str(&report).unwrap();
            let summary = match format {
                "agent" => &parsed["summary"],
                "sarif" => &parsed["runs"][0]["properties"],
                _ => {
                    assert_eq!(parsed["metrics"]["cache_hits"], usize::from(cached));
                    &parsed["metrics"]
                }
            };
            assert_eq!(summary["source_coverage"]["over_limit"], 1, "{format}");
            assert_eq!(summary["source_coverage"]["max_text_read_bytes"], 12);
            assert_eq!(summary["enforcement"], "block");
        }
    }
}

#[test]
fn baseline_diff_requires_full_confirmation_and_never_grows_allowances() {
    let dir = project();
    let root = dir.path();
    let old = r#"{"version":2,"fingerprints":{"a":2,"b":1,"gone":1}}"#;
    fs::write(root.join("old.json"), old).unwrap();
    fs::write(
        root.join("current.json"),
        r#"{"version":2,"fingerprints":{"a":1,"b":2,"new":1}}"#,
    )
    .unwrap();
    let mut args = vec![
        "baseline-diff",
        "old.json",
        "current.json",
        "--format",
        "json",
    ];
    let report: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(report["unseen"], serde_json::json!({"a":1,"gone":1}));
    assert!(report.get("resolved").is_none());
    args.extend(["--write-ratchet", "next.json"]);
    run(root, &args, 2);
    assert!(!root.join("next.json").exists());
    args.push("--complete");
    let report: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(report["resolved"], serde_json::json!({"a":1,"gone":1}));
    assert_eq!(report["introduced"], serde_json::json!({"b":1,"new":1}));
    let next: Value = serde_json::from_slice(&fs::read(root.join("next.json")).unwrap()).unwrap();
    assert_eq!(next["fingerprints"], serde_json::json!({"a":1,"b":1}));
    assert_eq!(next["fingerprints"], report["persistent"]);
    run(root, &args, 2);
    assert_eq!(fs::read_to_string(root.join("old.json")).unwrap(), old);
    fs::write(
        root.join("v1.json"),
        r#"{"version":1,"fingerprints":["a","b"]}"#,
    )
    .unwrap();
    run(
        root,
        &["baseline-diff", "next.json", "v1.json", "--complete"],
        0,
    );
}

#[test]
fn baseline_follows_a_line_shift_but_rejects_the_same_count_in_another_file() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    fs::write(&path, "breakpoint()\n").unwrap();
    run(
        root,
        &["check", "main.py", "--write-baseline", "base.json"],
        1,
    );
    fs::write(&path, "# shifted\nbreakpoint()\n").unwrap();
    run(root, &["check", "main.py", "--baseline", "base.json"], 0);
    fs::write(&path, "# fixed\n").unwrap();
    fs::write(root.join("other.py"), "breakpoint()\n").unwrap();
    run(root, &["check", "--baseline", "base.json"], 1);
}

#[path = "regression/rule_audit.rs"]
mod rule_audit;
