use super::{command, fs, project, run, Value};

#[test]
fn corpus_rejects_duplicate_names_before_selection_or_snapshot_writes() {
    let dir = project();
    let root = dir.path();
    let manifest = root.join("cases.toml");
    let snapshot = root.join("out.json");
    let args = [
        "corpus",
        "--manifest",
        "cases.toml",
        "--snapshot",
        "out.json",
    ];
    let reject = |extra: &[&str]| {
        let output = command(root).args(args).args(extra).output().unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains("duplicate corpus target `game`"), "{error}");
        assert_eq!(output.stdout, [] as [u8; 0]);
    };
    let game = "[[targets]]\nname='game'\nkind='local'\npath='missing'\n";
    fs::write(&manifest, game.repeat(2)).unwrap();
    reject(&[]);
    assert!(!snapshot.exists());

    fs::create_dir(root.join("assets")).unwrap();
    fs::write(root.join("assets/debug.py"), "breakpoint()\n").unwrap();
    fs::write(root.join("assets/main.py"), "pass\n").unwrap();
    let full = "[[targets]]\nname='full'\nkind='local'\npath='assets'\n";
    fs::write(
        &manifest,
        format!("{game}optional=true\n{full}{game}optional=true\n"),
    )
    .unwrap();
    fs::write(&snapshot, b"preserve").unwrap();
    for selected in ["full", "game"] {
        reject(&["--only", selected]);
        assert_eq!(fs::read(&snapshot).unwrap(), b"preserve");
    }

    let release =
        "[[targets]]\nname='release'\nkind='local'\npath='assets'\nexclude=['debug.py']\n";
    fs::write(&manifest, format!("{full}{release}")).unwrap();
    run(root, &args, 0);
    let data: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    assert_eq!(data["targets"]["full"]["files_scanned"], 2);
    assert_eq!(data["targets"]["release"]["files_scanned"], 1);
    let repeat = run(
        root,
        &[
            "corpus",
            "--manifest",
            "cases.toml",
            "--compare",
            "out.json",
        ],
        0,
    );
    assert_eq!(repeat.matches("(delta +0)").count(), 2, "{repeat}");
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
        root.join("lintpile.toml"),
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
