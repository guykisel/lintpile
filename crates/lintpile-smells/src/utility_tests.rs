use crate::{FileContext, Linter, LintpileConfig, SmellsLinter};

const RULE: &str = r"
id: project/tick-flush
language: Cpp
severity: warning
message: Review this flush
rule:
  matches:
    lintpile-unreal-tick-call:
      CALLEE: {regex: '^FlushAsyncLoading$'}
lintpile:
  triggers: [FlushAsyncLoading]
";

#[test]
fn tick_calls_reuse_execution_and_qualification_boundaries() {
    let source = r"void A::Tick(float dt) {
 FlushAsyncLoading();
 :: /* gap */ FlushAsyncLoading();
 [] { FlushAsyncLoading(); }();
 auto saved = [] { FlushAsyncLoading(); };
 (void)noexcept(FlushAsyncLoading());
 (void)sizeof(FlushAsyncLoading());
 using X = decltype(FlushAsyncLoading());
 (void)requires { FlushAsyncLoading(); };
 ns::FlushAsyncLoading();
 ::ns::FlushAsyncLoading();
 obj.FlushAsyncLoading();
 FlushAsyncLoadingLater();
 struct Helper { void Other() { FlushAsyncLoading(); } };
}
struct Foo { void TickComponent(float dt) { FlushAsyncLoading(); } };
void Other(int Tick) { FlushAsyncLoading(); }
";
    let rules = SmellsLinter::from_yaml_str(RULE).unwrap();
    let ctx = FileContext::from_bytes("a.cpp".into(), "a.cpp".into(), source.as_bytes().to_vec());
    for prefilter in [true, false] {
        let hits = rules.evaluate(&ctx, &LintpileConfig::default(), prefilter);
        let calls: Vec<_> = hits
            .iter()
            .map(|hit| {
                let span = hit.location.span.unwrap();
                (
                    hit.location.line_col.unwrap().line,
                    &source[span.start..span.end],
                )
            })
            .collect();
        assert_eq!(
            calls,
            [
                (2, "FlushAsyncLoading()"),
                (3, ":: /* gap */ FlushAsyncLoading()"),
                (4, "FlushAsyncLoading()"),
                (16, "FlushAsyncLoading()")
            ]
        );
    }
}

#[test]
fn utilities_are_cpp_only_and_cannot_be_shadowed() {
    let direct = RULE.replace("lintpile-unreal-tick-call", "lintpile-cpp-direct-call");
    let site = RULE.replace(
        "  matches:\n    lintpile-unreal-tick-call:\n      CALLEE: {regex: '^FlushAsyncLoading$'}",
        "  kind: call_expression\n  matches: lintpile-unreal-tick-site",
    );
    for (name, yaml) in [
        ("lintpile-unreal-tick-call", RULE),
        ("lintpile-cpp-direct-call", direct.as_str()),
        ("lintpile-unreal-tick-site", site.as_str()),
    ] {
        SmellsLinter::from_yaml_str(yaml).unwrap();
        let other = yaml
            .replace("Cpp", "JavaScript")
            .replace("tick-flush", "other");
        let mixed = format!("{RULE}\n---\n{other}");
        let error = SmellsLinter::from_yaml_str(&mixed).err().unwrap();
        assert!(error.to_string().contains(name), "{error}");
        let shadow = format!("{RULE}\nutils:\n  {name}: {{kind: identifier}}");
        let error = SmellsLinter::from_yaml_str(&shadow).err().unwrap();
        assert!(
            error
                .to_string()
                .contains(&format!("reserved C++ utility {name}")),
            "{error}"
        );
    }
    assert!(SmellsLinter::from_yaml_str(&RULE.replace("CALLEE:", "NAME:")).is_err());
}

#[test]
fn tick_utility_exports_callers_captures_to_messages_and_fixes() {
    let yaml = RULE
        .replace("regex: '^FlushAsyncLoading$'", "pattern: $NAME")
        .replace("Review this flush", "Review $NAME")
        + "fix: 'defer($NAME)'\n";
    let linter = SmellsLinter::from_yaml_str(&yaml).unwrap();
    let ctx = FileContext::from_bytes(
        "a.cpp".into(),
        "a.cpp".into(),
        b"void Tick() { ::FlushAsyncLoading(); obj.FlushAsyncLoading(); ns::FlushAsyncLoading(); }"
            .to_vec(),
    );
    let hits = linter.check_file(&ctx, &LintpileConfig::default());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].message, "Review FlushAsyncLoading");
    assert_eq!(
        hits[0].fix.as_ref().unwrap().edits[0].replacement,
        "defer(FlushAsyncLoading)"
    );
}

#[test]
fn audit_recompiles_branches_with_the_same_utility() {
    let yaml = r"
id: project/branches
language: Cpp
message: Check call
severity: warning
rule:
  any:
    - pattern: Other()
    - matches:
        lintpile-unreal-tick-call:
          CALLEE: {regex: '^FlushAsyncLoading$'}
";
    let rules = SmellsLinter::from_yaml_str(yaml).unwrap();
    let ctx = FileContext::from_bytes(
        "a.cpp".into(),
        "a.cpp".into(),
        b"void Tick() {\n Other();\n FlushAsyncLoading();\n}".to_vec(),
    );
    let audits = rules.audit_rules(&[(ctx, LintpileConfig::default())]);
    assert_eq!(audits[0].branch_losses.len(), 2);
}

#[test]
fn script_calls_compile_for_each_grammar_and_export_captures() {
    let rule = |language: &str| {
        format!(
            r"
id: project/play-{language}
language: {language}
severity: warning
message: 'Review $OWNER'
rule:
  matches:
    lintpile-script-call:
      CALLEE: {{pattern: $OWNER.Play}}
"
        )
    };
    let mut rules = Vec::new();
    for language in ["JavaScript", "TypeScript", "Python", "CSharp"] {
        let yaml = rule(language);
        let shadow = format!("{yaml}utils:\n  lintpile-script-call: {{kind: identifier}}");
        let error = SmellsLinter::from_yaml_str(&shadow).err().unwrap();
        assert!(error.to_string().contains("reserved"), "{error}");
        rules.push(yaml);
    }
    let yaml = rules.join("---\n");
    let linter = SmellsLinter::from_yaml_str(&yaml).unwrap();
    for (language, path, source) in [
        ("JavaScript", "a.js", "audio.Play(1); audio.Play`tag`;"),
        ("TypeScript", "a.ts", "audio.Play(1); audio.Play`tag`;"),
        ("Python", "a.py", "audio.Play(1)\nf = audio.Play"),
        (
            "CSharp",
            "a.cs",
            "class A { void M() { audio.Play(1); Use(audio.Play); } }",
        ),
    ] {
        let ctx = FileContext::from_bytes(path.into(), path.into(), source.as_bytes().to_vec());
        let hits = linter.check_file(&ctx, &LintpileConfig::default());
        assert_eq!(hits.len(), 1, "{path}: {hits:?}");
        assert_eq!(hits[0].rule_id, format!("project/play-{language}"));
        assert_eq!(hits[0].message, "Review audio");
        assert_eq!(
            ctx.snippet(hits[0].location.span.unwrap()),
            Some("audio.Play(1)")
        );
    }
    let foreign = rule("Cpp").replace("pattern: $OWNER.Play", "pattern: $OWNER");
    let error = SmellsLinter::from_yaml_str(&format!("{yaml}---\n{foreign}"))
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("lintpile-script-call"),
        "{error}"
    );
}
