//! Only compile and execute programs authored in this test, never external rule fixtures.
use super::{fixture_command, fs, project, run, Path, Value};
use std::process::Output;

fn build(root: &Path) -> Output {
    fixture_command(root, "rustc")
        .args(["--edition=2021", "main.rs", "-o"])
        .arg(root.join(format!("probe{}", std::env::consts::EXE_SUFFIX)))
        .output()
        .expect("run rustc for controlled fixture")
}

fn observe(root: &Path) -> Vec<u8> {
    let compiled = build(root);
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let binary = root.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
    let result = fixture_command(root, binary.to_str().expect("UTF-8 fixture path"))
        .output()
        .expect("execute compiled fixture");
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stderr, b"");
    result.stdout
}

#[test]
fn default_fix_preserves_embedded_data_for_unchanged_rust_consumers() {
    let dir = project();
    let root = dir.path();
    let data = root.join("token.txt");
    let source = root.join("main.rs");
    let equality = r#"fn main() { println!("{}", include_str!("token.txt") == "abc"); }
"#;
    let sized = format!("const TOKEN: &[u8; 3] = include_bytes!(\"token.txt\");\n{equality}");
    fs::write(&data, b"abc").unwrap();
    fs::write(&source, &sized).unwrap();
    let baseline = observe(root);
    assert_eq!(baseline, b"true\n");
    for flags in [vec![], vec![], vec!["--no-cache"]] {
        let mut args = vec!["check", "--format", "agent", "token.txt"];
        args.extend(flags);
        let report: Value = serde_json::from_str(&run(root, &args, 0)).unwrap();
        let findings = report["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1);
        let finding = &findings[0];
        assert_eq!(finding["rule_id"], "files/final-newline");
        assert_eq!(finding["span"], serde_json::json!({"start":3,"end":3}));
        assert_eq!(finding["fix"]["safety"], "unsafe");
        assert_eq!(fs::read(&data).unwrap(), b"abc");
    }
    for args in [
        &["fix", "--diff", "--format", "agent", "token.txt"][..],
        &["fix", "--format", "agent", "token.txt"],
        &["fix", "--format", "agent"],
    ] {
        let report: Value = serde_json::from_str(&run(root, args, 0)).unwrap();
        assert_eq!(report["summary"]["edits"], 0);
        assert_eq!(report["notices"][0]["reason"], "unsafe_fix");
        assert_eq!(fs::read(&data).unwrap(), b"abc");
        assert_eq!(fs::read_to_string(&source).unwrap(), sized);
    }
    assert_eq!(observe(root), baseline);

    // Negative controls prove the compiler and the runtime comparison each catch a failure.
    run(root, &["fix", "--unsafe-fixes", "token.txt"], 0);
    assert_eq!(fs::read(&data).unwrap(), b"abc\n");
    let failure = build(root);
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("E0308"));
    fs::write(&source, equality).unwrap();
    assert_eq!(observe(root), b"false\n");
    fs::write(&data, b"abc").unwrap();
    assert_eq!(observe(root), baseline);
}

#[test]
fn safe_fixture_changes_bytes_and_preserves_evaluation() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    // The test rule only models these typed expressions, not arbitrary Rust.
    fs::write(
        root.join("rules/test.yaml"),
        r"id: test/identity
language: Rust
severity: warning
message: simplify
rule:
  pattern: std::convert::identity($A)
fix: '($A)'
lintpile:
  safety: safe
",
    )
    .unwrap();
    let input = r#"fn identity(n: i32) -> i32 { n * 3 }
fn main() {
    let mut calls = 0;
    let mut next = || { calls += 1; 4 };
    // ruleid: test/identity
    let result = 2 * std::convert::identity(next() + 1);
    // ruleid: test/identity
    let skipped = false && std::convert::identity(next() > 0);
    // ok: test/identity
    let local = identity(2);
    let message = "é
second";
    println!("{result} {skipped} {calls} {local} {message}");
}
"#;
    let expected = input.replace("std::convert::identity(", "(");
    let path = root.join("main.rs");
    fs::write(&path, input).unwrap();
    fs::write(root.join("tests/example.rs"), input).unwrap();
    fs::write(root.join("tests/example.fixed.rs"), &expected).unwrap();
    let summary = run(root, &["test-rules", "tests"], 0);
    assert!(summary.contains("1 transformation(s)"), "{summary}");
    let before = observe(root);
    assert_eq!(before, "10 false 1 6 é\nsecond\n".as_bytes());
    let preview = run(root, &["fix", "--diff", "main.rs"], 0);
    assert!(
        preview.contains("+    let result = 2 * (next() + 1);"),
        "{preview}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), input);
    run(root, &["fix", "main.rs"], 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert_eq!(observe(root), before);
    run(root, &["fix", "main.rs"], 0);
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
}
