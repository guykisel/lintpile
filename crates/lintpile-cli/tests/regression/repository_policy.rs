//! Exercise the checkout's policy, not a second configuration assembled in tests.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::common::{assert_rule_routes, RouteCase};
use super::registration::{catalog, registration};
use super::{fs, project_with, run_json, Path, TempDir, Value};

fn repository(files: &[(&str, &str)]) -> TempDir {
    let dir = project_with(files);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = vec![repo.join("lintpile.toml")];
    lintpile_core::collect_files_recursive(
        &repo.join("crates/lintpile-cli/rules/project"),
        &lintpile_core::rule_sources::is_yaml,
        &mut sources,
    )
    .expect("enumerate project rules");
    for source in sources {
        let dest = dir
            .path()
            .join(source.strip_prefix(&repo).expect("repository policy path"));
        fs::create_dir_all(dest.parent().expect("policy directory")).expect("create directory");
        fs::copy(source, dest).expect("copy repository policy");
    }
    dir
}

#[test]
fn missing_project_rules_block_self_check() {
    let dir = repository(&[("src/lib.rs", "fn clean() {}\n")]);
    let root = dir.path();
    fs::remove_dir_all(root.join("crates/lintpile-cli/rules/project")).unwrap();
    super::pack_policy::rejected(
        root,
        &["check", "src/lib.rs"],
        "required YAML rule directory",
    );
}

#[test]
fn project_rules_reach_their_intended_paths() {
    let dir = repository(&[]);
    let root = dir.path();
    // A fixture basename would match the test-only globs even if a production
    // selector disappeared. Exercise both direct and nested source files.
    let sample = r#"fn scan(text: &str, expr: Node) {
    // std::fs::read("comment")
    let _ = std::fs::read("sample");
    for line in text.lines() { inspect(line); }
    let _ = expr.text().split_once("==");
}
"#;
    let host = ("arch/forbidden-import", 3);
    let syntax = [
        host,
        ("project/expression-text-split", 5),
        ("project/physical-line-syntax", 4),
    ];
    let paths: &[RouteCase<'_>] = &[
        ("crates/lintpile-arch/src/lib.rs", &syntax),
        ("crates/lintpile-smells/src/nested/scan.rs", &syntax),
        ("crates/lintpile-unreal/src/nested/scan.rs", &syntax),
        ("crates/lintpile-files/src/nested/scan.rs", &[host]),
        ("crates/unreal-ini/src/lib.rs", &[host]),
        ("crates/lintpile-engine/src/lib.rs", &[]),
    ];

    let snapshot = "fn scan(file: FileContext, ctx: WorkspaceContext) {
    let _ = file.abs_path.is_file();
    let _ = ctx.fs.exists(&file.rel_path);
    let _ = ctx.fs.exists(&file.abs_path);
    let _ = Location::file(file.abs_path.clone());
    let _ = Location::file(file.rel_path.clone());
}
";
    let probe = [
        ("project/snapshot-path", 2),
        ("project/absolute-rule-path", 4),
        ("project/absolute-rule-path", 5),
    ];
    let snapshot_paths: &[RouteCase<'_>] = &[
        ("crates/lintpile-arch/src/lib.rs", &probe),
        ("crates/lintpile-smells/src/nested/scan.rs", &probe),
        ("crates/lintpile-unreal/src/nested/scan.rs", &probe),
        ("crates/lintpile-files/src/nested/scan.rs", &probe),
        ("crates/lintpile-engine/src/lib.rs", &[]),
    ];

    let output = r#"use std::io::{self, stdout as report, Write};
fn scan() {
    println!("debug");
    std::print!("progress");
    ::std::println!("done");
    let _ = std::io::stdout();
    let _ = io::stdout().lock();
    let _ = vendor::io::stdout();
    let _ = format!("message");
    other::println!("custom");
}
"#;
    let writes = [
        ("arch/forbidden-import", 1),
        ("project/rule-stdout", 3),
        ("arch/forbidden-import", 4),
        ("arch/forbidden-import", 5),
        ("arch/forbidden-import", 6),
        ("arch/forbidden-import", 7),
    ];
    let output_paths: &[RouteCase<'_>] = &[
        ("crates/lintpile-arch/src/lib.rs", &writes),
        ("crates/lintpile-files/src/nested/scan.rs", &writes),
        ("crates/lintpile-smells/src/lib.rs", &writes),
        ("crates/lintpile-unreal/src/nested/scan.rs", &writes),
        ("crates/lintpile-app/src/lib.rs", &[]),
        ("crates/lintpile-cli/src/main.rs", &[]),
    ];

    let markdown = r#"fn scan(file: &FileContext) {
    let _ = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
    let _ = file.is_markdown();
}
"#;
    let local = [("project/manual-markdown-detection", 2)];
    let markdown_paths: &[RouteCase<'_>] = &[
        (
            "crates/lintpile-files/src/native/text/40_whitespace.rs",
            &local,
        ),
        ("crates/lintpile-smells/src/lib.rs", &local),
        ("crates/lintpile-core/src/rule.rs", &[]),
    ];

    let threshold = "fn check(version: i32) {
    if version >= 1016 {}
    if version >= UE5_PACKAGE_SAVED_HASH {}
}
";
    let version = [("project/rust-version-threshold", 2)];
    let version_paths: &[RouteCase<'_>] = &[
        ("crates/lintpile-cli/tests/version.rs", &version),
        ("crates/lintpile-unreal/src/version.rs", &version),
    ];

    let lookup = "fn lookup(items: &[u8], i: usize) {
    let _ = (!items.is_empty()).then_some(items[0]);
    let _ = (i < items.len()).then_some(items[i]);
    let _ = (i < items.len()).then(|| items[i]);
}
";
    let eager = [("project/eager-index", 2), ("project/eager-index", 3)];
    let lookup_paths: &[RouteCase<'_>] = &[("crates/lintpile-core/src/lookup.rs", &eager)];

    let pairs = "fn repeated(values: &[u8]) -> bool {
    values.windows(2).any(|pair| pair[0] == pair[1])
}
";
    let pair_paths: &[RouteCase<'_>] = &[(
        "crates/lintpile-unreal/src/scan.rs",
        &[("project/window-pair", 2)],
    )];

    // A hint should reach test code without blocking the check.
    let fixture = r#"fn setup() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    Command::new("git").current_dir(cwd).arg("init").status().unwrap();
}
"#;
    let git = [("project/git-fixture-env", 4)];
    let fixture_paths: &[RouteCase<'_>] = &[
        ("crates/lintpile-cli/tests/setup.rs", &git),
        ("crates/lintpile-cli/tests/nested/setup.rs", &git),
        ("crates/lintpile-cli/src/setup.rs", &[]),
    ];

    let mut covered = BTreeSet::new();
    for (source, cases, exit) in [
        (sample, paths, 1),
        (snapshot, snapshot_paths, 1),
        (output, output_paths, 1),
        (markdown, markdown_paths, 1),
        (threshold, version_paths, 1),
        (lookup, lookup_paths, 0),
        (pairs, pair_paths, 0),
        (fixture, fixture_paths, 0),
    ] {
        assert_rule_routes(root, source, exit, cases);
        for (_, hits) in cases {
            covered.extend(hits.iter().map(|&(id, _)| id));
        }
    }
    for rule in catalog(root) {
        let id = rule["id"].as_str().expect("registered ID");
        if id.starts_with("project/") {
            assert!(covered.contains(id), "add a positive path for {id}");
        }
    }
}

fn architecture_hits(files: &[(&str, &str)]) -> Vec<Value> {
    let dir = repository(files);
    let root = dir.path();
    let rules = catalog(root);
    let mut args = vec![
        "check",
        "--no-cache",
        "--require-source",
        "--format",
        "json",
    ];
    args.extend(files.iter().map(|&(path, _)| path));
    let mut report = run_json(root, &args, 1);
    assert_eq!(report["metrics"]["files_scanned"], files.len());
    let mut hits = std::mem::take(
        report["diagnostics"]
            .as_array_mut()
            .expect("diagnostics array"),
    );
    // A dense fixture also trips unrelated heuristics such as high coupling.
    hits.retain(|hit| {
        matches!(
            hit["rule_id"].as_str(),
            Some(
                "arch/forbidden-import"
                    | "arch/forbidden-dependency"
                    | "arch/no-circular-dependencies"
            )
        )
    });
    for hit in &hits {
        assert_eq!(hit["linter"], "arch");
        assert_eq!(registration(&rules, hit)["fixable"], false);
    }
    hits
}

fn path(hit: &Value) -> String {
    hit["location"]["path"]
        .as_str()
        .expect("diagnostic path")
        .replace('\\', "/")
}

#[test]
fn host_paths_in_macros_keep_the_original_byte_span() {
    for (env, file) in [
        (
            r#"matches!(std::env::var_os("MODE"), Some(_))"#,
            r#"std::matches!((std::fs::read("asset"), 1), (Ok(_), 1),)"#,
        ),
        (
            r#"format!("{mode:?}", mode = std::env::var_os("MODE"))"#,
            r#"std::format!("{:?}", std::fs::read("asset"))"#,
        ),
        (
            r#"vec![std::env::var_os("MODE"); 2]"#,
            r#"std::vec![std::fs::read("asset"),]"#,
        ),
    ] {
        let env = format!("fn check() {{ /* α */ let _ = {env}; }}\n");
        let file = format!("fn check() {{ /* α */ let _ = {file}; }}\n");
        assert_host_spans(&env, &file);
    }
}

fn assert_host_spans(env: &str, file: &str) {
    let packs = "crates/lintpile-files/src/input.rs";
    let ini = "crates/unreal-ini/src/input.rs";
    let hits = architecture_hits(&[(packs, env), (ini, file)]);
    assert_eq!(hits.len(), 2);
    for (hit, expected, source, prefix) in [
        (&hits[0], packs, env, "std::env::var_os"),
        (&hits[1], ini, file, "std::fs"),
    ] {
        assert_eq!(path(hit), expected);
        assert_eq!(hit["rule_id"], "arch/forbidden-import");
        let start = source
            .find(prefix)
            .expect("fixture contains forbidden path");
        assert_eq!(
            hit["location"]["span"],
            serde_json::json!({"start": start, "end": start + prefix.len()})
        );
    }
}

#[test]
fn rule_pack_inputs_come_from_the_context() {
    let read = "fn load() { let _ = std::fs::read(\"sample\"); }\n";
    let hits = architecture_hits(&[
        ("crates/lintpile-formats/src/lib.rs", read),
        ("crates/lintpile-resolution/src/lib.rs", read),
        ("crates/lintpile-syntax/src/lib.rs", read),
        ("crates/lintpile-smells/src/lib.rs", read),
        ("crates/lintpile-smells/src/nested/check.rs", read),
        ("crates/lintpile-smells/src/rule_sources.rs", read),
        ("crates/lintpile-smells/src/nested/quiet.rs", "// std::fs::read is not a snapshot read\nfn load(ctx: &WorkspaceContext) { let _ = ctx.fs.read_bytes(path); }\n"),
        ("crates/lintpile-files/src/lib.rs", "fn load() { let _ = std::env::var(\"MODE\"); }\n"),
        ("crates/lintpile-unreal/src/lib.rs", "use std::process::Command;\n"),
        ("crates/lintpile-arch/src/lib.rs", "use std::env::var_os;\n"),
        ("crates/lintpile-cli/src/lib.rs", "use std::process::Command;\n"),
        ("crates/lintpile-smells/src/main.rs", "// std::env::var\nuse std::process::ExitCode;\nuse std::env::consts::OS;\n"),
        ("crates/lintpile-arch/src/cwd.rs", "use std::env::current_dir;\n"),
        ("crates/lintpile-files/src/temp.rs", "fn tmp() { let _ = std::env::temp_dir(); }\n"),
        ("crates/lintpile-smells/src/all.rs", "use std::env::vars;\n"),
        ("crates/lintpile-smells/src/native.rs", "use std::env::vars_os;\n"),
    ]);
    for hit in &hits {
        assert_eq!(hit["rule_id"], "arch/forbidden-import");
    }
    assert_eq!(
        hits.iter().map(path).collect::<Vec<_>>(),
        [
            "crates/lintpile-arch/src/cwd.rs",
            "crates/lintpile-arch/src/lib.rs",
            "crates/lintpile-files/src/lib.rs",
            "crates/lintpile-files/src/temp.rs",
            "crates/lintpile-formats/src/lib.rs",
            "crates/lintpile-resolution/src/lib.rs",
            "crates/lintpile-smells/src/all.rs",
            "crates/lintpile-smells/src/lib.rs",
            "crates/lintpile-smells/src/native.rs",
            "crates/lintpile-smells/src/nested/check.rs",
            "crates/lintpile-smells/src/rule_sources.rs",
            "crates/lintpile-syntax/src/lib.rs",
            "crates/lintpile-unreal/src/lib.rs"
        ]
    );
}

#[test]
fn direct_dependencies_respect_layers() {
    const PACKS: [&str; 6] = [
        "lintpile-files",
        "lintpile-gamemaker",
        "lintpile-godot",
        "lintpile-arch",
        "lintpile-smells",
        "lintpile-unreal",
    ];
    const PRESENTATION: [&str; 4] = ["lintpile-cli", "lintpile-app", "lintpile-output", "clap"];
    let mut crates = vec![
        "lintpile-core",
        "lintpile-resolution",
        "lintpile-syntax",
        "lintpile-formats",
        "lintpile-unreal-patterns",
        "lintpile-unreal-inputs",
        "lintpile-unity",
        "lintpile-runner",
        "lintpile",
        "lintpile-engine",
        "lintpile-vcs",
        "lintpile-telemetry",
    ];
    crates.extend(PACKS);
    crates.extend(PRESENTATION);

    // One synthetic manifest per name, every direction except self. In particular
    // the stock library selects packs, while the runner must not do so.
    let manifest = |name| format!("crates/{name}/Cargo.toml");
    let mut expected = BTreeSet::new();
    let mut files = Vec::new();
    for &from in &crates {
        let mut source = format!("[package]\nname='{from}'\nversion='0.1.0'\n[dependencies]\n");
        for &to in &crates {
            if from == to {
                continue;
            }
            writeln!(source, "{to}='1'").unwrap();
            let forbidden = match from {
                "lintpile-core" => {
                    !matches!(to, "clap" | "lintpile-unreal-patterns" | "lintpile-formats")
                }
                "lintpile-unity" => !matches!(
                    to,
                    "lintpile-core" | "lintpile-resolution" | "lintpile-formats"
                ),
                "lintpile-syntax" | "lintpile-resolution" | "lintpile-unreal-inputs" => {
                    !matches!(to, "lintpile-core" | "lintpile-formats")
                }
                "lintpile-formats" => true,
                "lintpile" => PRESENTATION.contains(&to),
                "lintpile-runner" => {
                    PRESENTATION.contains(&to) || PACKS.contains(&to) || to == "lintpile"
                }
                _ if PACKS.contains(&from) => {
                    PACKS.contains(&to)
                        || matches!(
                            to,
                            "lintpile"
                                | "lintpile-runner"
                                | "lintpile-engine"
                                | "lintpile-vcs"
                                | "lintpile-cli"
                        )
                }
                _ => false,
            };
            if forbidden {
                expected.insert((manifest(from), manifest(to)));
            }
        }
        files.push((manifest(from), source));
    }
    let inputs: Vec<_> = files
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    let mut cycles = Vec::new();
    for hit in architecture_hits(&inputs) {
        let related = hit["related"].as_array().expect("related manifests");
        if hit["rule_id"] == "arch/no-circular-dependencies" {
            let mut group = vec![path(&hit)];
            group.extend(related.iter().map(path));
            group.sort_unstable();
            cycles.push(group);
            continue;
        }
        assert_eq!(hit["rule_id"], "arch/forbidden-dependency");
        assert_eq!(related.len(), 1, "{hit}");
        let edge = (path(&hit), path(&related[0]));
        assert!(
            expected.remove(&edge),
            "unexpected or duplicate ban: {edge:?}"
        );
    }
    assert!(expected.is_empty(), "missing bans: {expected:?}");
    let mut members: Vec<_> = crates.into_iter().map(manifest).collect();
    members.sort_unstable();
    assert_eq!(cycles, [members], "expected a single cycle group");
}
