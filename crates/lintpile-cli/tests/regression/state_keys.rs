use super::{command, fs, init_git, project, run, Path, Value};

const CONFIG: &str = r#"[linters.state_keys.quest]
sources = ["quest.py", "dialogue.js", "providers.py"]
writers = ["set_flag", "clear_flag"]
readers = ["has_flag"]
"#;
const WRITE: &str = "set_flag('harbor_repaired', True)\n";
const READ: &str = "// café\nhas_flag(\"harbour_repaired\");\n";

fn setup(root: &Path) {
    fs::write(root.join("lintpile.toml"), CONFIG).expect("write fixture");
    fs::write(root.join("quest.py"), WRITE).expect("write fixture");
    fs::write(root.join("dialogue.js"), READ).expect("write fixture");
    fs::write(root.join("providers.py"), "# external providers\n").expect("write fixture");
}

fn hits(root: &Path, args: &[&str]) -> Vec<Value> {
    let mut cmd = vec!["check", "--shadow", "--format", "json"];
    cmd.extend_from_slice(args);
    let report: Value = serde_json::from_str(&run(root, &cmd, 0)).expect("JSON report");
    report["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| d["rule_id"] == "state-keys/possible-typo")
        .cloned()
        .collect()
}

#[test]
fn state_keys_join_the_declared_inventory_even_in_scoped_and_staged_checks() {
    let dir = project();
    let root = dir.path();
    setup(root);
    let full = hits(root, &["--no-cache"]);
    assert_eq!(full.len(), 1);
    let d = &full[0];
    assert_eq!(d["location"]["path"], "dialogue.js");
    assert_eq!(
        d["location"]["span"]["start"],
        READ.find("harbour").unwrap()
    );
    assert_eq!(d["related"][0]["location"]["path"], "quest.py");
    assert_eq!(
        d["related"][0]["location"]["span"]["start"],
        WRITE.find("harbor").unwrap()
    );
    assert_eq!(d["confidence"], "medium");
    assert!(d["fix"].is_null());
    for path in ["dialogue.js", "quest.py"] {
        assert_eq!(hits(root, &[path]), full);
    }
    assert_eq!(hits(root, &["providers.py"]), Vec::<Value>::new());
    let git = init_git(root);
    git(&[
        "add",
        "lintpile.toml",
        "quest.py",
        "dialogue.js",
        "providers.py",
    ]);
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
    fs::write(root.join("dialogue.js"), format!("{READ}// staged\n")).expect("write fixture");
    git(&["add", "dialogue.js"]);
    fs::write(
        root.join("providers.py"),
        "clear_flag('harbour_repaired')\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &["dialogue.js"]), Vec::<Value>::new());
    assert_eq!(hits(root, &["--staged"]), full);
    git(&["add", "providers.py"]);
    assert_eq!(hits(root, &["--staged"]), Vec::<Value>::new());
}

#[test]
fn state_keys_do_not_guess_through_ambiguity_or_incomplete_sources() {
    let dir = project();
    let root = dir.path();
    setup(root);
    let provider = root.join("providers.py");
    for text in [
        "set_flag(name)",
        "set_flag(f'{prefix}_repaired')",
        "clear_flag('harbour_repaired')",
        "set_flag('harbour_repiared')",
        "set_flag(",
        "\0",
    ] {
        fs::write(&provider, format!("{text}\n")).expect("write fixture");
        assert_eq!(hits(root, &["dialogue.js"]), Vec::<Value>::new(), "{text}");
    }
    fs::remove_file(&provider).expect("remove provider");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    fs::write(
        &provider,
        "# set_flag('harbour_repaired')\nother.set_flag('harbour_repaired')\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]).len(), 1);
    fs::write(
        root.join("lintpile.toml"),
        format!("{CONFIG}external_keys = ['harbour_repaired']\n"),
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
}

#[test]
fn state_keys_distinguish_namespaces_and_direct_calls() {
    let dir = project();
    let root = dir.path();
    setup(root);
    fs::write(
        root.join("quest.py"),
        "seen('chapter_aldro')
seen('chapter_aldor')
seen(name)
obj.seen('chapter_aldro')
# seen('chapter_aldro')
",
    )
    .expect("write fixture");
    fs::write(
        root.join("dialogue.js"),
        "unlock('chapter_aldor'); set_flag('chapter_aldro');\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    fs::write(
        root.join("lintpile.toml"),
        format!(
            "{CONFIG}
[linters.state_keys.badges]
sources = ['quest.py', 'dialogue.js']
readers = ['seen']
writers = ['unlock']
"
        ),
    )
    .expect("write fixture");
    let found = hits(root, &[]);
    assert_eq!(found.len(), 1);
    assert!(found[0]["message"].as_str().unwrap().contains("badges"));
}

#[test]
fn state_keys_reject_unsupported_inputs() {
    let dir = project();
    for config in [
        CONFIG.replace("quest.py", "*.py"),
        CONFIG.replace("quest.py", "../other.py"),
        CONFIG.replace("quest.py", "quest.txt"),
        CONFIG.replace("set_flag", "obj..set_flag"),
        CONFIG.replace("set_flag", "obj[0].set_flag"),
        CONFIG.replace("set_flag", "obj().set_flag"),
        CONFIG.replace("quest.py", "providers.py"),
    ] {
        fs::write(dir.path().join("lintpile.toml"), config).expect("write fixture");
        let output = command(dir.path())
            .arg("check")
            .output()
            .expect("invoke lintpile");
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("state_keys"));
    }
}

#[test]
fn state_keys_require_opt_in_and_a_unique_close_spelling() {
    let dir = project();
    let root = dir.path();
    setup(root);
    let config = root.join("lintpile.toml");
    let reader = root.join("dialogue.js");
    let writer = root.join("quest.py");
    for settings in [
        "",
        &format!("{CONFIG}\n[rules]\n'state-keys/possible-typo' = 'off'\n"),
    ] {
        fs::write(&config, settings).expect("configure project");
        assert_eq!(hits(root, &[]), Vec::<Value>::new());
    }
    fs::write(&config, CONFIG).expect("enable rule");
    fs::write(&writer, "set_flag('harbour_repaired')\n").expect("write longer key");
    fs::write(&reader, "has_flag(/* key */ 'harbor_repaired');\n").expect("read shorter key");
    assert_eq!(hits(root, &[]).len(), 1);
    for key in [
        "harbour_repaired",
        "harbour_repaired2",
        "harbour_REPAIRED",
        "other_key",
    ] {
        fs::write(&reader, format!("has_flag('{key}');\n")).expect("read distinct key");
        assert_eq!(hits(root, &[]), Vec::<Value>::new(), "{key}");
    }
}

#[test]
fn qualified_state_calls_require_the_entire_receiver_chain() {
    let dir = project();
    let root = dir.path();
    let config = r#"[linters.state_keys.flags]
sources = ["write.py", "read.js"]
readers = ["$session.flags.get", "this.flags.get"]
writers = ["self.flags.set", "$session.flags.set"]
"#;
    let write = "self . flags . set('harbor_repaired', True)\n";
    let read = r#"$session /* shared */ .flags.get('harbour_repaired');
this.flags.get('harbour_repaired');
other.flags.get('harbour_repaired');
other.$session.flags.get('harbour_repaired');
$session['flags'].get('harbour_repaired');
$session().flags.get('harbour_repaired');
get('harbour_repaired');
"$session.flags.set('harbour_repaired')";
// $session.flags.set('harbour_repaired')
other.flags.set('harbour_repaired');
"#;
    fs::write(root.join("lintpile.toml"), config).expect("configuration");
    fs::write(root.join("write.py"), write).expect("writer");
    fs::write(root.join("read.js"), read).expect("readers");
    let full = hits(root, &[]);
    assert_eq!(full.len(), 2);
    for (d, offset) in full
        .iter()
        .zip(read.match_indices("harbour").map(|(i, _)| i))
    {
        assert_eq!(d["location"]["span"]["start"], offset);
        assert_eq!(d["related"][0]["location"]["path"], "write.py");
    }
    assert_eq!(hits(root, &["write.py"]), full);
    for argument in ["'harbour_repaired'", "prefix + name"] {
        fs::write(
            root.join("read.js"),
            format!("{read}$session.flags.set({argument}, true);\n"),
        )
        .expect("provider");
        assert_eq!(hits(root, &["write.py"]), Vec::<Value>::new());
    }
}
