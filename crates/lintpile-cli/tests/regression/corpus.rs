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
    fs::remove_file(&snapshot).unwrap();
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

#[test]
fn corpus_keeps_source_gaps_separate_from_expected_counts() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache=false\nmax_text_read_bytes=64\n",
    )
    .unwrap();
    let game = root.join("game");
    fs::create_dir(&game).unwrap();
    let source = game.join("score.lua");
    let snapshot = root.join("out.json");
    let args = [
        "corpus",
        "--manifest",
        "cases.toml",
        "--snapshot",
        "out.json",
    ];
    let configure = |files, count, extra: &str| {
        fs::write(root.join("cases.toml"), format!(
            "[[targets]]\nname='game'\nkind='local'\npath='game'\n[targets.expect]\nfiles={files}\n{extra}\n[targets.expect.rules]\n'smells/lua-todo-error'={count}\n"
        )).unwrap();
    };
    let read = || serde_json::from_slice::<Value>(&fs::read(&snapshot).unwrap()).unwrap();
    configure(1, 0, "");
    fs::write(&source, b"error(\"TODO\")\n--\0\n").unwrap();
    let report = run(root, &args, 0);
    assert!(report.contains("incomplete source"), "{report}");
    let mut old = read();
    assert_eq!(old["targets"]["game"]["source_coverage"]["binary"], 1);
    old["targets"]["game"]
        .as_object_mut()
        .unwrap()
        .remove("source_coverage");
    fs::write(root.join("legacy.json"), old.to_string()).unwrap();

    configure(1, 0, "require_source=true");
    let before = fs::read(&snapshot).unwrap();
    let reject = || {
        let result = command(root).args(args).output().unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(
            error.contains("game") && error.contains("incomplete source"),
            "{error}"
        );
        assert_eq!(fs::read(&snapshot).unwrap(), before);
    };
    reject();
    fs::write(&source, b"--\xff\n").unwrap();
    reject();
    fs::write(&source, [b'x'; 65]).unwrap();
    reject();
    fs::write(game.join("other.lua"), b"error(\"TODO\")\n").unwrap();
    configure(2, 1, "require_source=true");
    reject();
    fs::write(&source, b"error(\"invalid input\")\n").unwrap();
    fs::write(game.join("icon.png"), [0; 65]).unwrap();
    configure(3, 1, "require_source=true");
    let compare = |path| {
        run(
            root,
            &["corpus", "--manifest", "cases.toml", "--compare", path],
            0,
        )
    };
    assert!(compare("legacy.json").contains("previous source coverage unknown"));
    assert!(compare("out.json").contains("previous source coverage incomplete"));
    fs::rename(&snapshot, root.join("incomplete.json")).unwrap();
    run(root, &args, 0);
    assert_eq!(read()["targets"]["game"]["source_coverage"]["binary"], 0);
    let unchanged = compare("out.json");
    assert!(unchanged.contains("(delta +0)"));
    assert!(!unchanged.contains("previous source coverage"));
}

#[test]
fn corpus_snapshot_preserves_reference_manifest_and_unselected_sources() {
    let manifest = "[[targets]]\nname='game'\nkind='local'\npath='Game'\n\
        [[targets]]\nname='tools'\nkind='local'\npath='Tools'\n\
        [[targets]]\nname='optional'\nkind='local'\npath='Missing'\noptional=true\n";
    let dir = super::project_with(&[
        ("lintpile.toml", "[workspace]\nvcs='none'\ncache=false\n"),
        ("cases.toml", manifest),
        ("Game/play.py", "pass\n"),
        ("Tools/bake.py", "breakpoint()\n"),
    ]);
    let root = dir.path();
    let args = ["corpus", "--manifest", "cases.toml"];
    let baseline = "Reports/base.json";
    run(
        root,
        &[args.as_slice(), &["--snapshot", baseline]].concat(),
        0,
    );
    let reference = fs::read(root.join(baseline)).unwrap();
    fs::write(root.join("Game/play.py"), "breakpoint()\n").unwrap();
    let comparison = [args.as_slice(), &["--compare", baseline]].concat();
    let inputs = [baseline, "cases.toml", "Game/play.py", "Tools/bake.py"];
    let original = inputs.map(|path| fs::read(root.join(path)).unwrap());
    let refuse = |target: &str, out: &str| {
        let output = command(root)
            .args(&comparison)
            .args(["--only", target, "--snapshot", out])
            .output()
            .unwrap();
        let err = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{out}: {err}");
        assert!(
            err.contains("--snapshot") && err.contains("new file"),
            "{err}"
        );
        for (input, expected) in inputs.iter().zip(&original) {
            assert_eq!(
                &fs::read(root.join(input)).unwrap(),
                expected,
                "{input} after {out}"
            );
        }
    };
    refuse("game", baseline);
    refuse("optional", baseline);
    refuse("game", "Reports/../Reports/base.json");
    #[cfg(windows)]
    if root.join("reports/BASE.json").exists() {
        refuse("game", "reports/BASE.json");
    }
    #[cfg(windows)]
    {
        refuse("game", "Reports/base.json:metrics");
        assert!(!root.join("Reports/base.json:metrics").exists());
    }
    for input in inputs {
        let link = root.join("linked.json");
        fs::hard_link(root.join(input), &link).unwrap();
        refuse("game", "linked.json");
        fs::remove_file(link).unwrap();
    }
    let publish = |target: &str, out: &str| {
        let publication = [
            comparison.as_slice(),
            &["--only", target, "--snapshot", out],
        ]
        .concat();
        run(root, &publication, 0);
        serde_json::from_slice::<Value>(&fs::read(root.join(out)).unwrap()).unwrap()
    };
    let selected = publish("game", "Next/base.json");
    let targets = selected["targets"].as_object().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(
        targets["game"]["diagnostics_by_rule"]["smells/python-breakpoint"],
        1
    );
    let skipped = publish("optional", "skipped.json");
    assert_eq!(skipped["targets"], serde_json::json!({}));
    let repeat = run(root, &comparison, 0);
    assert!(
        repeat
            .lines()
            .any(|l| l.starts_with("game") && l.contains("(delta +1)")),
        "{repeat}"
    );
    assert!(
        repeat
            .lines()
            .any(|l| l.starts_with("tools") && l.contains("(delta +0)")),
        "{repeat}"
    );
    assert_eq!(fs::read(root.join(baseline)).unwrap(), reference);
}

#[test]
fn corpus_snapshot_requires_a_fresh_file_even_without_comparison() {
    let dir = super::project_with(&[("empty.toml", "targets=[]\n"), ("existing.json", "keep\n")]);
    let root = dir.path();
    let args = [
        "corpus",
        "--manifest",
        "empty.toml",
        "--snapshot",
        "existing.json",
    ];
    run(root, &args, 2);
    assert_eq!(fs::read(root.join("existing.json")).unwrap(), b"keep\n");
    #[cfg(unix)]
    {
        fs::remove_file(root.join("existing.json")).unwrap();
        std::os::unix::fs::symlink("missing.json", root.join("existing.json")).unwrap();
        run(root, &args, 2);
        assert!(!root.join("missing.json").exists());
        assert!(root.join("existing.json").is_symlink());
    }
}
