use super::{command, fs, init_git, project, rule, Value};
use std::fmt::Write;
use std::path::Path;

fn invoke(root: &Path, args: &[&str], code: i32) -> (String, String) {
    let out = command(root).args(args).output().expect("run lintpile");
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    (
        String::from_utf8(out.stdout).expect("UTF-8 stdout"),
        String::from_utf8(out.stderr).expect("UTF-8 stderr"),
    )
}

#[test]
fn override_typo_warns_without_changing_severity_and_strict_prevents_writes() {
    let dir = project();
    let root = dir.path();
    let path = root.join("test.txt");
    let input = b"\xef\xbb\xbfhello\n";
    fs::write(&path, input).unwrap();
    let config = root.join("lintpile.toml");
    fs::write(&config, "[rules]\n'files/no-bmo'='error'\n").unwrap();
    let args = ["check", "--format", "json", "test.txt"];
    for _ in 0..2 {
        let (report, warning) = invoke(root, &args, 0);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["diagnostics"][0]["rule_id"], "files/no-bom");
        assert_eq!(json["diagnostics"][0]["severity"], "warning");
        assert!(
            warning.contains("files/no-bmo") && warning.contains("related name: `files/no-bom`"),
            "{warning}"
        );
    }
    let (stdout, error) = invoke(root, &["fix", "--strict-rule-ids", "test.txt"], 2);
    assert_eq!(stdout, "");
    assert!(error.contains("files/no-bmo"));
    assert_eq!(fs::read(&path).unwrap(), input);
    fs::write(&config, "[rules]\n'files/no-bom'='error'\n").unwrap();
    let (report, warning) = invoke(root, &args, 1);
    assert_eq!(warning, "");
    assert_eq!(
        serde_json::from_str::<Value>(&report).unwrap()["diagnostics"][0]["severity"],
        "error"
    );
}

#[test]
fn overrides_use_the_final_catalog_even_without_scanning() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n\"test/extra\"='off'\n",
    )
    .unwrap();
    fs::write(root.join("extra.yaml"), rule("extra", "report($A)", "pass")).unwrap();
    let (out, error) = invoke(root, &["rules", "--strict-rule-ids"], 2);
    assert_eq!(out, "");
    assert!(error.contains("test/extra") && !error.contains("related name"));
    let (out, warning) = invoke(
        root,
        &[
            "explain",
            "test/extra",
            "--rule",
            "extra.yaml",
            "--strict-rule-ids",
            "--format",
            "json",
        ],
        0,
    );
    assert_eq!(warning, "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["effective_severity"],
        "off"
    );
}

#[test]
fn staged_overrides_name_the_winning_inherited_source_not_the_checkout() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(
        root.join("lintpile.toml"),
        "extends=['first.toml', 'second.toml']\n",
    )
    .unwrap();
    for file in ["first.toml", "second.toml"] {
        fs::write(root.join(file), "[rules]\n'files/no-bmo'='off'\n").unwrap();
    }
    git(&["add", "."]);
    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n'files/no-bom'='off'\n",
    )
    .unwrap();
    fs::remove_file(root.join("second.toml")).unwrap();
    let (_, error) = invoke(root, &["check", "--staged", "--strict-rule-ids"], 2);
    assert!(
        error.contains("second.toml") && !error.contains("first.toml"),
        "{error}"
    );
    assert_eq!(error.matches("files/no-bmo").count(), 1);
    invoke(root, &["rules", "--strict-rule-ids"], 0);
}

#[test]
fn override_warnings_bound_details_and_escape_keys() {
    let dir = project();
    let root = dir.path();
    let mut config = String::from("[rules]\n\"a\\nline\"='off'\n");
    for i in 1..=7 {
        writeln!(config, "'missing/{i}'='off'").unwrap();
    }
    for count in [8, 9] {
        if count == 9 {
            config.push_str("'missing/8'='off'\n");
        }
        fs::write(root.join("lintpile.toml"), &config).unwrap();
        let (_, message) = invoke(root, &["rules"], 0);
        assert!(message.contains(r"a\nline"), "{message}");
        assert_eq!(message.matches("[rules] override").count(), 8);
        assert_eq!(message.lines().count(), count);
        assert_eq!(message.contains("more unregistered"), count == 9);
    }
}
