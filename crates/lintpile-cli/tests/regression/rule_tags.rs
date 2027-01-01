use super::{fs, pack_policy::rejected, project_with, run_json, shadow_diagnostics, Value};

const YAML: &str = "unreal/cpp-include-engine-h";
const HEADER: &str = "#include \"Tile.generated.h\"\n#include \"Engine.h\"\nUCLASS()\nclass GAME_API UTile : public UObject { GENERATED_BODY() };\n";

#[test]
fn unreal_tag_selects_loaded_owners_without_moving_target_gates() {
    let dir = project_with(&[("Tile.h", HEADER)]);
    let root = dir.path();
    let config = root.join("lintpile.toml");
    let native = "unreal/cpp-generated-include-order";
    let list = |args: &[&str]| {
        let mut cmd = vec!["rules", "--format", "json", "--tag", "unreal"];
        cmd.extend_from_slice(args);
        run_json(root, &cmd, 0)
    };
    let rules = list(&[]);
    let rules = rules.as_array().unwrap();
    for (id, owner) in [
        (YAML, "yaml"),
        ("smells/unreal-unimplemented-macro", "yaml"),
    ] {
        assert_eq!(
            rules
                .iter()
                .filter(|r| r["id"] == id && r["linter"] == owner)
                .count(),
            1
        );
    }
    assert!(!rules.iter().any(|r| r["id"] == "files/no-bom"));
    assert_eq!(
        rules.iter().any(|r| r["id"] == native),
        cfg!(feature = "unreal")
    );
    let tags = "[rule_tags]\nunreal='info'\n";
    fs::write(&config, tags).unwrap();
    let hits = || shadow_diagnostics(root, &["Tile.h"]);
    assert!(!hits().iter().any(|d| d["rule_id"] == YAML));
    let policy = format!("[targets]\nunreal='5.5'\n{tags}");
    fs::write(&config, &policy).unwrap();
    let mut expected = vec![YAML];
    if cfg!(feature = "unreal") {
        expected.push(native);
    }
    expected.sort_unstable();
    for _ in 0..2 {
        let findings = hits();
        let mut ids: Vec<_> = findings
            .iter()
            .map(|d| d["rule_id"].as_str().unwrap())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, expected);
        assert!(findings.iter().all(|d| d["severity"] == "info"));
    }
    let explain = || run_json(root, &["explain", YAML, "--format", "json"], 0);
    assert_eq!(explain()["effective_severity"], "info");
    fs::write(&config, policy.replace("info", "off")).unwrap();
    assert_eq!(hits(), Vec::<Value>::new());
    fs::write(
        &config,
        format!(
            "{}[rules]\n'{YAML}'='error'\n",
            policy.replace("info", "off")
        ),
    )
    .unwrap();
    assert_eq!(explain()["effective_severity"], "error");
    let returned = hits();
    assert_eq!(returned.len(), 1);
    assert_eq!(returned[0]["rule_id"], YAML);
    assert_eq!(returned[0]["severity"], "error");
    fs::write(&config, "").unwrap();
    let reduced = list(&["--no-builtin-rules"]);
    assert!(!reduced.as_array().unwrap().iter().any(|r| r["id"] == YAML));
}

#[test]
fn tags_follow_replacements_not_paths_and_conflicts_fail_before_writes() {
    let yaml = "id: unreal/cpp-include-engine-h\nlanguage: Python\nseverity: warning\nmessage: probe\nrule: {pattern: 'trace()'}\nlintpile:\n  tags: [studio, gameplay]\n";
    let dir = project_with(&[
        ("rules/team.yaml", yaml),
        ("main.py", "trace()\n"),
        ("approved.json", "original"),
    ]);
    let root = dir.path();
    let config = root.join("lintpile.toml");
    fs::write(&config, "[rule_tags]\nunreal='off'\nstudio='info'\n").unwrap();
    let hits = shadow_diagnostics(root, &["main.py"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["severity"], "info");
    let listed = run_json(root, &["rules", "--tag", "studio", "--format", "json"], 0);
    assert_eq!(listed[0]["id"], YAML);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    fs::write(
        root.join("main.py"),
        format!("trace() # lintpile-ignore[{YAML}]\n"),
    )
    .unwrap();
    assert_eq!(shadow_diagnostics(root, &["main.py"]), Vec::<Value>::new());
    fs::write(&config, "[rule_tags]\ngameplay='off'\nstudio='error'\n").unwrap();
    rejected(
        root,
        &["check", "--write-baseline", "approved.json", "main.py"],
        YAML,
    );
    assert_eq!(fs::read(root.join("approved.json")).unwrap(), b"original");
}

#[test]
fn tag_policy_preserves_baseline_occurrences_and_records_configuration() {
    let dir = project_with(&[("sample.txt", "missing newline")]);
    let root = dir.path();
    let snapshot = |level: &str| -> Value {
        fs::write(
            root.join("lintpile.toml"),
            format!("[rule_tags]\nformatting='{level}'\n"),
        )
        .unwrap();
        let hits = shadow_diagnostics(root, &["--write-baseline", "approved.json", "sample.txt"]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["severity"], level);
        let report = run_json(
            root,
            &[
                "check",
                "--baseline",
                "approved.json",
                "--format",
                "json",
                "sample.txt",
            ],
            0,
        );
        assert_eq!(report["metrics"]["diagnostics_baselined"], 1);
        serde_json::from_slice(&fs::read(root.join("approved.json")).unwrap()).unwrap()
    };
    let first = snapshot("info");
    let next = snapshot("error");
    assert_eq!(first["fingerprints"], next["fingerprints"]);
    assert_ne!(
        first["provenance"]["configuration"],
        next["provenance"]["configuration"]
    );
}

#[test]
fn tag_defaults_do_not_opt_in_to_localization_or_unknown_rules() {
    let archive = "Content/Localization/Game/fr/Game.archive";
    let bytes: Vec<_> = "\u{feff}{\"FormatVersion\":2,\"Namespace\":\"\",\"Subnamespaces\":[]}"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let dir = project_with(&[(archive, bytes)]);
    let root = dir.path();
    let config = root.join("lintpile.toml");
    fs::write(&config, "[rule_tags]\nencoding='error'\n").unwrap();
    assert_eq!(shadow_diagnostics(root, &[archive]), Vec::<Value>::new());
    fs::write(
        &config,
        "[rule_tags]\nencoding='error'\n[rules]\n'files/no-bom'='warning'\n",
    )
    .unwrap();
    let hits = shadow_diagnostics(root, &[archive]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["rule_id"], "files/no-bom");
    fs::write(config, "[rule_tags]\nunknown_tag='off'\n").unwrap();
    rejected(root, &["rules", "--strict-rule-ids"], "unknown_tag");
}

#[test]
fn inherited_tags_allow_an_exact_override_before_fixing() {
    let dir = project_with(&[
        ("base.toml", "[rule_tags]\nfiles='off'\n"),
        ("probe.txt", "probe"),
    ]);
    let root = dir.path();
    let source = root.join("probe.txt");
    let config = root.join("lintpile.toml");
    let policy = "extends=['base.toml']\n[rule_tags]\nformatting='off'\n";
    fs::write(&config, policy).unwrap();
    super::run(root, &["fix", "--unsafe-fixes", "probe.txt"], 0);
    assert_eq!(fs::read(&source).unwrap(), b"probe");
    fs::write(
        &config,
        format!("{policy}[rules]\n'files/final-newline'='warning'\n"),
    )
    .unwrap();
    super::run(root, &["fix", "--unsafe-fixes", "probe.txt"], 0);
    assert_eq!(fs::read(&source).unwrap(), b"probe\n");
    super::run(root, &["fix", "--unsafe-fixes", "probe.txt"], 0);
    assert_eq!(fs::read(&source).unwrap(), b"probe\n");
}
