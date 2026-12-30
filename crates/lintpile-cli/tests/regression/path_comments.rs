// lintpile-ignore-file[files/no-absolute-paths]: synthetic path fixtures for this rule
use super::*;

fn paths(root: &Path, file: &str, exit: i32) -> Vec<(u64, String, String)> {
    let report = run(root, &["check", file, "--format", "agent"], exit);
    let json: Value = serde_json::from_str(&report).expect("agent report");
    json["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .filter(|d| d["rule_id"] == "files/no-absolute-paths")
        .map(|d| {
            (
                d["line"].as_u64().expect("line number"),
                d["severity"].as_str().expect("severity").to_owned(),
                d["message"].as_str().expect("message").to_owned(),
            )
        })
        .collect()
}

#[test]
fn path_examples_require_parser_evidence_and_do_not_hide_code() {
    let dir = project();
    let root = dir.path();
    let source = r#"// Example: /home/player/game
/* α
 * /Users/player/asset
 */
const url = "https://example.org"; const sdk = "/home/live/sdk";
const text = `
// /home/live/template
`;
const active = "/home/live/a"; // /home/player/game
/* /home/player/game */ const next = "/home/live/b";
"#;
    fs::write(root.join("main.ts"), source).unwrap();
    for _ in 0..2 {
        let hits = paths(root, "main.ts", 1);
        let summary: Vec<_> = hits
            .iter()
            .map(|(line, severity, _)| (*line, severity.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (1, "hint"),
                (3, "hint"),
                (5, "error"),
                (7, "error"),
                (9, "error"),
                (10, "error")
            ]
        );
        assert!(hits[5].2.contains("/home/live/b"));
    }
}

#[test]
fn comments_respect_policy_without_guessing_from_text() {
    let dir = project();
    let root = dir.path();
    let example = "// /home/player/game\n";
    fs::write(root.join("demo.ts"), example).unwrap();
    assert_eq!(paths(root, "demo.ts", 0)[0].1, "hint");
    for (name, source) in [
        ("demo.txt", example),
        ("config.json", r#"{"description":"/home/player/game"}"#),
        (
            "demo.rs",
            r##"mod tests { const SDK: &str = r#"// /home/player/game"#; }"##,
        ),
    ] {
        fs::write(root.join(name), source).unwrap();
        assert_eq!(paths(root, name, 1)[0].1, "error");
    }
    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n'files/no-absolute-paths' = 'error'\n",
    )
    .unwrap();
    assert_eq!(paths(root, "demo.ts", 1)[0].1, "error");
}

#[test]
fn rust_test_ranges_are_not_suppression_comments() {
    let dir = project();
    let root = dir.path();
    let source = r##"#[cfg(test)]
mod cases {
    const DATA: &str = r#"lintpile-ignore-file[*]"#;
    fn nested() { let _dir = "/home/player/case"; }
}
#[test]
fn sample() { let _sdk = "C:\\Users\\player\\sdk"; let _alt = "/home/player/alt"; }
#[cfg(not(test))]
mod tests { const SDK: &str = "/home/live/sdk"; }
const TEXT: &str = r#"#[cfg(test)]"#;
mod regular { const SDK: &str = "/home/live/path"; }
"##;
    fs::write(root.join("lib.rs"), source).unwrap();
    let hits = paths(root, "lib.rs", 1);
    let summary: Vec<_> = hits
        .iter()
        .map(|(line, severity, _)| (*line, severity.as_str()))
        .collect();
    assert_eq!(
        summary,
        [(4, "hint"), (7, "hint"), (9, "error"), (11, "error")]
    );
}

#[test]
fn schema_descriptions_are_not_live_settings() {
    let dir = project();
    let root = dir.path();
    let file = "catalog.json";
    let schema = r#"{"tools":[{"name":"build","inputSchema":{"type":"object","properties":{
      "game":{"description":"α \"try\" /home/player/game"},
      "sdk":{"description":"/home/example/sdk","default":"/home/live/sdk"},
      "nested":{"properties":{"path":{"description":"C:\\Users\\Player\\Game"}}},
      "data":{"default":{"description":"/home/live/value"}}
    }}}]}"#;
    fs::write(root.join(file), schema).unwrap();
    for _ in 0..2 {
        let hits = paths(root, file, 1);
        assert_eq!(
            hits.iter().map(|h| (h.0, h.1.as_str())).collect::<Vec<_>>(),
            [(2, "hint"), (3, "error"), (4, "hint"), (5, "error")]
        );
        assert!(hits[1].2.contains("/home/live/sdk"));
    }
    let report = run(root, &["check", file, "--format", "json"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    let hits: Vec<_> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hit| hit["rule_id"] == "files/no-absolute-paths")
        .map(|hit| {
            let span = &hit["location"]["span"];
            &schema[usize::try_from(span["start"].as_u64().unwrap()).unwrap()
                ..usize::try_from(span["end"].as_u64().unwrap()).unwrap()]
        })
        .collect();
    assert_eq!(
        hits,
        [
            "/home/player/game",
            "/home/live/sdk",
            r"C:\\Users\\Player\\Game",
            "/home/live/value"
        ]
    );
    let direct = r#"{"$schema":"https://json-schema.org/draft/2020-12/schema","properties":{"game":{"description":"/home/player/game"}}}"#;
    for text in [
        direct.replace("$schema", "other"),
        format!("{direct},"),
        direct.replace("description", "default"),
        direct.replace("description", "examples"),
        direct.replace("description", "description_alias"),
        direct.replace("description", "description\":\"text\",\"description"),
    ] {
        fs::write(root.join(file), text).unwrap();
        assert_eq!(paths(root, file, 1)[0].1, "error");
    }
    fs::write(root.join(file), direct).unwrap();
    assert_eq!(paths(root, file, 0)[0].1, "hint");
    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n'files/no-absolute-paths' = 'error'\n",
    )
    .unwrap();
    assert_eq!(paths(root, file, 1)[0].1, "error");
}

#[test]
fn syntax_is_lazy_across_suppressions_examples_and_rules() {
    let dir = project();
    let root = dir.path();
    let scan = |name: &str, parses: usize| {
        let traces = tempdir().unwrap();
        let trace = traces.path().join("parse.json");
        let result = command(root)
            .env("LINTPILE_LOG", "info")
            .arg("--trace-perf")
            .arg(&trace)
            .args(["check", "--format", "json", "--shadow", name])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let events: Vec<Value> = serde_json::from_slice(&fs::read(trace).unwrap()).unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| e["ph"] == "B" && e["name"] == "lintpile::ast_parse")
                .count(),
            parses,
            "{name}"
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let player = "player.py";
    let source = concat!(
        "# α /home/player/example\r\n",
        "sdk = \"/home/live/sdk\"\r\n",
        "breakpoint() # lintpile-ignore[smells/python-breakpoint]\r\n",
        "breakpoint()\r\n",
    );
    fs::write(root.join(player), source).unwrap();
    let cold = scan(player, 1);
    let warm = scan(player, 0);
    assert_eq!(cold["diagnostics"], warm["diagnostics"]);
    assert_eq!(warm["metrics"]["cache_hits"], 1);
    assert_eq!(cold["metrics"]["diagnostics_suppressed"], 1);
    let hits: Vec<_> = cold["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["rule_id"] != "files/line-endings")
        .map(|d| {
            (
                d["rule_id"].as_str().expect("rule"),
                d["severity"].as_str().expect("severity"),
                d["location"]["line_col"]["line"].as_u64().expect("line"),
            )
        })
        .collect();
    assert_eq!(
        hits,
        [
            ("files/no-absolute-paths", "hint", 1),
            ("files/no-absolute-paths", "error", 2),
            ("smells/python-breakpoint", "error", 4)
        ]
    );
    fs::write(
        root.join(player),
        source.replace("lintpile-ignore", "lintpile-IGNORE"),
    )
    .unwrap();
    assert_eq!(scan(player, 1)["metrics"]["diagnostics_suppressed"], 0);
    fs::write(root.join("info.txt"), "plain text\n").unwrap();
    scan("info.txt", 0);
}
