use super::{fs, init_git, project, run, Path, Value};

const CONFIG: &str = r#"[targets]
endless-sky = "0.11.5"
[linters.endless_sky]
sources = ["quest.txt", "dialogue.txt", "plugin.txt"]
condition_prefixes = ["port: "]
"#;
const READ: &str =
    "conversation radio\n\tbranch ready\n\t\thas \"port: harbour repaired\" # signal\n";
const WRITE: &str = "mission Beacon\n\ton accept\n\t\tconversation\n\t\t\taction\n\t\t\t\tset `port: harbor repaired`\n";

fn findings(root: &Path, args: &[&str]) -> Vec<Value> {
    let mut cmd = vec!["check", "--shadow", "--format", "json"];
    cmd.extend_from_slice(args);
    let report: Value = serde_json::from_str(&run(root, &cmd, 0)).expect("JSON report");
    report["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["rule_id"] == "endless-sky/condition-key-mismatch")
        .cloned()
        .collect()
}

#[test]
fn condition_keys_require_a_unique_writer_and_complete_inputs() {
    let dir = project();
    let root = dir.path();
    let config = root.join("lintpile.toml");
    let plugin = root.join("plugin.txt");
    fs::write(root.join("quest.txt"), WRITE).unwrap();
    fs::write(root.join("dialogue.txt"), READ).unwrap();
    fs::write(&plugin, "# No other provider.\n").unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::write(&config, CONFIG).unwrap();
    let hits = findings(root, &["--no-cache"]);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["location"]["path"], "dialogue.txt");
    assert_eq!(
        hit["location"]["span"]["start"],
        READ.find("port:").unwrap()
    );
    assert_eq!(hit["related"][0]["location"]["path"], "quest.txt");
    assert_eq!(
        hit["related"][0]["location"]["span"]["start"],
        WRITE.find("port:").unwrap()
    );
    assert_eq!(hit["confidence"], "medium");
    assert!(hit["fix"].is_null());
    for scope in [&[][..], &[], &["dialogue.txt"], &["quest.txt"]] {
        assert_eq!(findings(root, scope), hits);
    }
    for other in [
        WRITE.replace("harbor", "harbour"),
        WRITE.replace("harbor", "harbours"),
        WRITE.to_owned(),
        "event old\n\tclear \"port: harbour repaired\"\n".into(),
        "conversation other\n\taction\n\t\t\"port: harbour repaired\" += 1\n".into(),
        "mission \"unterminated\n".into(),
    ] {
        fs::write(&plugin, &other).unwrap();
        assert!(findings(root, &["dialogue.txt"]).is_empty(), "{other}");
    }
    fs::write(&plugin, [255]).unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::remove_file(&plugin).unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::write(&plugin, "# no providers\n").unwrap();
    assert_eq!(findings(root, &[]), hits);
    for cfg in [
        format!("{CONFIG}external_conditions=['port: harbour repaired']\n"),
        CONFIG.replace("0.11.5", "0.9"),
        CONFIG.replace("port: ", "ship: "),
        format!("{CONFIG}[workspace]\nexclude=['plugin.txt']\n"),
    ] {
        fs::write(&config, &cfg).unwrap();
        assert!(findings(root, &[]).is_empty(), "{cfg}");
    }
}

#[test]
fn condition_keys_use_proposed_data_not_checkout_spelling() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let path = root.join("quest.txt");
    let exact = WRITE.replace("harbor", "harbour");
    fs::write(root.join("lintpile.toml"), CONFIG).unwrap();
    fs::write(root.join("dialogue.txt"), READ).unwrap();
    fs::write(root.join("plugin.txt"), "# empty\n").unwrap();
    fs::write(&path, &exact).unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "base",
    ]);
    fs::write(&path, WRITE).unwrap();
    git(&["add", "quest.txt"]);
    fs::write(&path, &exact).unwrap();
    assert_eq!(findings(root, &["--staged"]).len(), 1);
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
}

#[test]
fn condition_keys_do_not_guess_from_prose_or_substitutions() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), CONFIG).unwrap();
    fs::write(root.join("plugin.txt"), "# empty\n").unwrap();
    for (read, write, expected) in [
        ("harbour repaired", "harbor repaired", 1),
        ("old lock repaired", "old lock gate repaired", 1),
        ("earned authorization", "earned auth", 1),
        ("gate 1 repaired", "gate 2 repaired", 0),
        ("<port> harbour repaired", "<port> harbor repaired", 0),
        ("gate: active", "gate: active", 0),
    ] {
        fs::write(
            root.join("dialogue.txt"),
            READ.replace("harbour repaired", read),
        )
        .unwrap();
        fs::write(
            root.join("quest.txt"),
            WRITE.replace("harbor repaired", write),
        )
        .unwrap();
        assert_eq!(findings(root, &[]).len(), expected, "{read}");
    }
    fs::write(root.join("quest.txt"), WRITE).unwrap();
    for other in [
        READ.replace("conversation", "outfit"),
        READ.replace("has", "# has"),
        "conversation radio\n\tbranch ready\n\t\t`has \"port: harbour repaired\"`\n".into(),
    ] {
        fs::write(root.join("dialogue.txt"), &other).unwrap();
        assert!(findings(root, &[]).is_empty(), "{other}");
    }
}

const CHOICES: &str = r#"conversation supplies
    choice
        `Find a map`
            goto map
            to display
                not map
        `Read the map`
            goto read
            to display
                has map
                not read
        `Find a compass`
            goto compass
            to display
                "stock" <= 1
                not map
        `Use the compass`
            goto use
            to display
                has compass
                not use
    label map
    action
        set map
    label compass
    action
        set compass
    label read
    `You read the map.`
    label use
    `You use the compass.`
"#;

#[test]
fn dialogue_gates_require_independent_sibling_evidence() {
    let dir = project();
    let root = dir.path();
    let cfg = "[targets]\nendless-sky='0.11.5'\n[linters.endless_sky]\nsources=['story.txt']\n";
    fs::write(root.join("lintpile.toml"), cfg).unwrap();
    let check = |text: &str| {
        fs::write(root.join("story.txt"), text).expect("story");
        let report: Value = serde_json::from_str(&run(
            root,
            &["check", "--shadow", "--format", "json", "story.txt"],
            0,
        ))
        .expect("report");
        report["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .filter(|d| d["rule_id"] == "endless-sky/sibling-choice-gate")
            .cloned()
            .collect::<Vec<_>>()
    };
    let hits = check(CHOICES);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(
        hit["location"]["span"]["start"],
        CHOICES.rfind("not map").unwrap() + 4
    );
    assert_eq!(
        hit["related"][0]["location"]["span"]["start"],
        CHOICES.find("set compass").unwrap() + 4
    );
    assert_eq!(hit["confidence"], "medium");
    assert!(hit["fix"].is_null());
    assert_eq!(check(CHOICES), hits);
    let display_first=CHOICES.replace(
        "goto compass\n            to display\n                \"stock\" <= 1\n                not map",
        "to display\n                \"stock\" <= 1\n                not map\n            goto compass",
    );
    assert_ne!(display_first, CHOICES);
    assert_eq!(check(&display_first).len(), 1);
    let cleanup=format!("{CHOICES}    label done\n    action\n        clear map\n        clear compass\n    `Bye.`\n        decline\n");
    assert_eq!(check(&cleanup), hits);
    for other in [
        cleanup.replace("decline", "goto map"),
        CHOICES.replace(
            "<= 1\n                not map",
            "<= 1\n                not compass",
        ),
        CHOICES.replace("has compass", "has map"),
        CHOICES.replace("set compass", "set map"),
        CHOICES.replace("set compass", "set compass\n        clear map"),
        CHOICES.replace("label compass", "label compass\n    label compass"),
        CHOICES.replace("    label compass", "conversation next\n    label compass"),
        CHOICES.replace(
            "has compass",
            "has compass\n                or\n                    has other",
        ),
        CHOICES.replace(
            "set compass",
            "set compass\n    action\n        clear compass",
        ),
        CHOICES.replace("goto map", "goto elsewhere"),
        CHOICES
            .replace("goto use", "goto read")
            .replace("not use", "not read"),
        CHOICES.replace(
            "set compass",
            "set compass\n    action\n        compass <?= 0",
        ),
        CHOICES.replace("label map", "label map\n    `not an action`"),
    ] {
        assert!(check(&other).is_empty(), "{other}");
    }
    fs::write(
        root.join("lintpile.toml"),
        format!("{cfg}external_conditions=['map']\n"),
    )
    .unwrap();
    assert_eq!(check(CHOICES), Vec::<Value>::new());
}
