use super::{fs, project, run, run_json};

#[test]
fn audit_and_safe_edits_require_the_matched_branch_inputs() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='none'\ncache_dir='.cache'\n[linters.files]\nenabled=false\n[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n").unwrap();
    for folder in ["rules", "tests"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    let yaml = r"id: probe/show
language: Python
severity: warning
message: 'Field [$FIELD]'
rule:
  any:
    - pattern: show($FIELD)
    - pattern: display($FIELD)
    - pattern: legacy($OTHER)
fix: 'read($FIELD)'
lintpile:
  safety: safe
";
    fs::write(root.join("rules/show.yml"), yaml).unwrap();
    let source = "# café\r\n# ruleid: probe/show\r\nshow(health)\r\n# ruleid: probe/show\r\ndisplay(score)\r\n# ruleid: probe/show\r\nlegacy(private_value)\r\n# ok: probe/show\r\nother(val)\r\n";
    let golden = source
        .replace("show(", "read(")
        .replace("display(", "read(");
    let file = "tests/hud.py";
    let path = root.join(file);
    fs::write(&path, source).unwrap();
    let check = |format| run_json(root, &["check", "--format", format, file], 0);
    let cold = check("json");
    let hits = &cold["diagnostics"];
    assert_eq!(hits.as_array().unwrap().len(), 3);
    assert_eq!(hits[2]["fix"]["safety"], "unsafe");
    let warm = check("json");
    assert_eq!(cold["metrics"]["cache_hits"], 0);
    assert_eq!(warm["metrics"]["cache_hits"], 1);
    assert_eq!(hits, &warm["diagnostics"]);
    let sarif = check("sarif");
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    for (i, result) in results.iter().enumerate() {
        assert_eq!(result.get("fixes").is_some(), i < 2);
    }

    fs::write(root.join("tests/hud.fixed.py"), &golden).unwrap();
    let report = run(root, &["lint-rules", "tests", "--format", "json"], 0);
    assert_eq!(
        report.matches("rule-audit/missing-capture").count(),
        2,
        "{report}"
    );
    let start = source.find("legacy").unwrap();
    assert!(report.contains(&format!(
        "hud.py bytes {start}..{}",
        start + "legacy(private_value)".len()
    )));
    assert!(!report.contains("private_value"));
    run(root, &["fix", "--diff", file], 0);
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
    for _ in 0..2 {
        run(root, &["fix", file], 0);
        assert_eq!(fs::read(&path).unwrap(), golden.as_bytes());
    }

    let siblings = yaml.replace(
        "fix: 'read($FIELD)'",
        "fix:\n  - {title: Get, template: get($OTHER)}\n  - {title: Read, template: read($FIELD)}",
    );
    fs::write(root.join("rules/show.yml"), siblings).unwrap();
    let group = &check("json")["diagnostics"][0]["fix"];
    assert_eq!(group["edits"].as_array().unwrap().len(), 2);
    assert_eq!(group["safety"], "unsafe");
    assert!(check("sarif")["runs"][0]["results"][0]
        .get("fixes")
        .is_none());
}
