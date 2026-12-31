use super::*;

const RULE: &str = "test/show";

struct Case {
    path: &'static str,
    header: &'static str,
    target: &'static str,
    example: usize,
}

#[test]
fn each_control_reaches_its_example_under_the_intended_target() {
    let cases = [
        Case {
            path: "stack.py",
            header: "# ruleid: test/show\n# lintpile-target: unreal=5.5",
            target: "4.27",
            example: 3,
        },
        Case {
            path: "literal.py",
            header: "name = 'lintpile-target: unreal=4.27, UI'\n# ruleid: test/show",
            target: "5.5",
            example: 3,
        },
        Case {
            path: "raw.py",
            header: "name = r\"\"\"\n# lintpile-target: unreal=4.27\n\"\"\"\n# ruleid: test/show",
            target: "5.5",
            example: 5,
        },
        Case {
            path: "alias.py",
            header: "# lintpile-target: unreal=5.5\n# ruleid: test/show",
            target: "4.27",
            example: 3,
        },
    ];
    let tmp = tempfile::tempdir().unwrap();
    let root = Utf8Path::from_path(tmp.path()).unwrap();
    let yaml = lintpile_smells::SmellsLinter::from_yaml_str(
        "id: test/show\nlanguage: Python\nseverity: warning\nmessage: test\nrule:\n  pattern: show($X)\nlintpile:\n  requires: { unreal: '>=5.0' }\n"
    ).unwrap();
    let linters: Vec<Box<dyn Linter>> = vec![Box::new(yaml)];
    fs::write(root.join("neighbor.py"), "# lintpile-target: Unreal=5.5\n# ruleid: test/show\nshow(score)\n# ok: test/show\nhide(score)\n").unwrap();
    for case in &cases {
        verify_case(root, &linters, case);
    }
}

fn verify_case(root: &Utf8Path, linters: &[Box<dyn Linter>], case: &Case) {
    let mut config = LintpileConfig::default();
    config.targets.insert("Unreal".into(), case.target.into());
    let path = root.join(case.path);
    let valid = format!("{}\nshow(hp)\n", case.header);
    for wrong in [false, true, false] {
        let input = if wrong {
            valid.replace("ruleid:", "ok:")
        } else {
            valid.clone()
        };
        fs::write(&path, &input).unwrap();
        let tests = run_inline_rule_tests(root, linters, &config).unwrap();
        let audit = audit_rules(root, linters, &config).unwrap();
        assert_eq!(
            (tests.files_tested, tests.assertions_checked, audit.fixtures),
            (2, 3, 2),
            "{}",
            case.path
        );
        assert_eq!(
            tests.passed(),
            !wrong,
            "{}: {:?}",
            case.path,
            tests.failures
        );
        assert_eq!(audit.failed(), wrong, "{}", case.path);
        let coverage = &audit.rules[RULE];
        assert_eq!(
            (coverage.positive, coverage.negative),
            (if wrong { 1 } else { 2 }, 1),
            "{}",
            case.path
        );
        if wrong {
            let [failure] = tests.failures.as_slice() else {
                panic!("expected one failure")
            };
            assert_eq!(failure.fixture, case.path);
            assert_eq!(failure.line, Some(case.example));
            assert!(
                matches!(&failure.mismatch, Some(Mismatch::UnexpectedHit { rule_id }) if rule_id == RULE)
            );
            assert!(audit
                .findings
                .iter()
                .any(|f| f.fixture.as_deref() == Some(case.path)
                    && f.line == Some(case.example)
                    && f.message.contains(RULE)));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), input);
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn overrides_keep_the_last_spelling_and_unrelated_targets() {
    let mut config = LintpileConfig::default();
    config.targets.insert("Unreal".into(), "4.27".into());
    config.targets.insert("Godot".into(), "4".into());
    let source = "\u{feff}-- lintpile-target: Unreal=5.0, unity=2022.3\r\n/* lintpile-target: UNREAL=5.5 */\r\n";
    let effective = parse_expectations(source).targets.apply(&config);
    assert_eq!(
        effective.targets,
        BTreeMap::from([
            ("UNREAL".into(), "5.5".into()),
            ("Godot".into(), "4".into()),
            ("unity".into(), "2022.3".into())
        ])
    );
}

#[test]
fn only_header_targets_advance_the_example_and_never_supply_one() {
    let target = "// lintpile-target: unreal=5.5";
    let eof = parse_expectations(&format!("// ok: test/show\n{target}\n"));
    assert!(eof.dangling.contains(&3));
    for other in [
        "// Example: lintpile-target: unreal=5.5",
        "/* lintpile-target: unreal=5.5 */ code",
        "show('lintpile-target: unreal=5.5')",
    ] {
        let parsed = parse_expectations(&format!("// ok: test/show\n{other}\nshow(hp)"));
        assert!(parsed.ok.contains_key(&2));
        assert!(!parsed.targets.is_target(1));
    }
    let source = format!(
        "{}{}\n// lintpile-target: unreal=4.27",
        "\n".repeat(19),
        target
    );
    let parsed = parse_expectations(&source);
    assert!(parsed.targets.is_target(19));
    assert!(!parsed.targets.is_target(20));
}

#[test]
fn exact_examples_keep_byte_offsets_across_target_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Utf8Path::from_path(tmp.path()).unwrap();
    let yaml = lintpile_smells::SmellsLinter::from_yaml_str(
        "id: test/show\nlanguage: Python\nseverity: warning\nmessage: test\nrule:\n  pattern: show($X)\n"
    ).unwrap();
    let linters: Vec<Box<dyn Linter>> = vec![Box::new(yaml)];
    fs::write(
        root.join("exact.py"),
        "\u{feff}# lintpile-exact: test/show 0..8\r\n# lintpile-target: unreal=5.5\r\nshow(hp)\r\n",
    )
    .unwrap();
    let config = LintpileConfig::default();
    let tests = run_inline_rule_tests(root, &linters, &config).unwrap();
    assert!(tests.passed(), "{:?}", tests.failures);
    assert_eq!(
        audit_rules(root, &linters, &config).unwrap().rules[RULE].positive,
        1
    );
}

#[test]
fn prefilter_masks_only_the_accepted_target_not_the_same_bytes_in_source() {
    let directive = "// lintpile-target: unreal=5.5\r\n";
    let source = format!("\u{feff}{directive}auto label = R\"(\r\n{directive})\";\r\n");
    let header = parse_expectations(&source).targets;
    let masked = mask_annotations(&source, &header);
    assert_eq!(
        masked,
        source
            .replacen(
                "lintpile-target: unreal=5.5",
                &" ".repeat(directive.len() - 5),
                1
            )
            .as_bytes()
    );
}
