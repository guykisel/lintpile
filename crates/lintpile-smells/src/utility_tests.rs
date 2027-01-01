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

const SLEEP: &str = r"
id: studio/imported-sleep
language: Python
severity: warning
message: Review a possible blocking wait
rule: {pattern: 'sleep($DELAY)'}
lintpile: {python_callee_binding: import}
";
const CALLBACK: &str = r"
id: studio/render-callback
language: Python
severity: hint
message: Review callback invocation during rendering
rule:
  pattern: notify()
  inside: {kind: function_definition, stopBy: end, has: {field: name, regex: '^render$'}}
lintpile: {python_callee_binding: parameter}
";

#[test]
fn python_callee_binding_at_each_use() {
    let source = r"from time import sleep
from events import notify
[sleep(1) for sleep in (sleep(2),)]
def render(notify, sleep):
    notify()
    sleep(3)
    [notify() for notify in handlers]
def update(notify):
    notify()
notify()
";
    let both = format!("{SLEEP}---\n{CALLBACK}");
    // Both spelling alone and the shared call utility admit shadowed calls.
    let structural = both
        .replace("lintpile: {python_callee_binding: import}", "")
        .replace("lintpile: {python_callee_binding: parameter}", "");
    let utility = structural.replace(
        "pattern: 'sleep($DELAY)'",
        "matches: {lintpile-script-call: {CALLEE: {pattern: sleep}}}",
    );
    let ctx = FileContext::from_bytes("a.py".into(), "a.py".into(), source.as_bytes().to_vec());
    for yaml in [&structural, &utility] {
        let rules = SmellsLinter::from_yaml_str(yaml).unwrap();
        let hits = rules.check_file(&ctx, &LintpileConfig::default());
        let calls: Vec<_> = hits
            .iter()
            .map(|d| {
                let span = d.location.span.unwrap();
                &source[span.start..span.end]
            })
            .collect();
        assert_eq!(
            calls,
            ["sleep(1)", "sleep(2)", "sleep(3)", "notify()", "notify()"]
        );
    }
    let wait = ("studio/imported-sleep", "sleep(2)");
    let render = ("studio/render-callback", "notify()");
    check_bindings(SLEEP, source, &[wait]);
    check_bindings(CALLBACK, source, &[render]);
    check_bindings(&both, source, &[wait, render]);
}

fn check_bindings(yaml: &str, source: &str, expected: &[(&str, &str)]) {
    let rules = SmellsLinter::from_yaml_str(yaml).unwrap();
    for prefix in ["", "# café\n"] {
        let text = format!("{prefix}{source}");
        let ctx = FileContext::from_bytes("a.py".into(), "a.py".into(), text.as_bytes().to_vec());
        let cfg = LintpileConfig::default();
        let hits = rules.check_file(&ctx, &cfg);
        assert_eq!(hits, rules.check_file_unfiltered(&ctx, &cfg).unwrap());
        let actual: Vec<_> = hits
            .iter()
            .map(|d| (d.rule_id.as_str(), d.location.span.unwrap()))
            .collect();
        let spans: Vec<_> = expected
            .iter()
            .map(|&(id, call)| {
                let start = text.find(call).unwrap();
                (id, lintpile_core::Span::new(start, start + call.len()))
            })
            .collect();
        assert_eq!(actual, spans);
    }
}

#[test]
fn python_callee_binding_requires_positive_evidence() {
    let yaml = SLEEP.replace("sleep($DELAY)", "$F($DELAY)");
    let rules = SmellsLinter::from_yaml_str(&yaml).unwrap();
    assert_ne!(
        rules.cache_key(),
        SmellsLinter::from_yaml_str(&yaml.replace(": import}", ": parameter}"))
            .unwrap()
            .cache_key()
    );
    for source in [
        "sleep(1)",
        "import time\ntime.sleep(1)",
        "from time import sleep\nsleep = wait\nsleep(1)",
        "from time import sleep\nfrom other import *\nsleep(1)",
        "from time import sleep\nsleep(1)\nbroken(",
    ] {
        let ctx = FileContext::from_bytes("a.py".into(), "a.py".into(), source.as_bytes().to_vec());
        assert!(
            rules
                .check_file(&ctx, &LintpileConfig::default())
                .is_empty(),
            "{source}"
        );
    }
}

#[test]
fn python_callee_binding_rejects_unsupported_rules() {
    for yaml in [
        SLEEP.replace("Python", "JavaScript"),
        SLEEP.replace("pattern: 'sleep($DELAY)'", "kind: identifier"),
        SLEEP.replace(": import}", ": global}"),
        SLEEP.replace(": import}", ": null}"),
        format!("{SLEEP}fix: 'wait($DELAY)'\n"),
    ] {
        assert!(SmellsLinter::from_yaml_str(&yaml).is_err(), "{yaml}");
    }
}

const WAIT: &str = r"
id: studio/imported-wait
language: Python
message: Review a possible blocking wait
rule: {pattern: 'time.sleep($DELAY)'}
lintpile: {python_receiver_binding: import}
";
const PLAY: &str = r"
id: studio/injected-play
language: Python
message: Review playback through injected audio
rule: {pattern: 'audio.play($CLIP)'}
lintpile: {python_receiver_binding: parameter}
";

#[test]
fn python_receiver_binding_at_each_use() {
    let source = r"import time
import audio
[time.sleep(1) for time in (time.sleep(2),)]
audio.play(3)
def render(audio, time):
    time.sleep(4)
    audio.play(5)
    [audio.play(6) for audio in devices]
";
    let wait = ("studio/imported-wait", "time.sleep(2)");
    let play = ("studio/injected-play", "audio.play(5)");
    check_bindings(WAIT, source, &[wait]);
    check_bindings(PLAY, source, &[play]);
    let both = format!("{WAIT}---\n{PLAY}");
    check_bindings(&both, source, &[wait, play]);
    let structural = both
        .replace("lintpile: {python_receiver_binding: import}", "")
        .replace("lintpile: {python_receiver_binding: parameter}", "");
    check_bindings(
        &structural,
        source,
        &[
            (wait.0, "time.sleep(1)"),
            wait,
            (wait.0, "time.sleep(4)"),
            (play.0, "audio.play(3)"),
            play,
            (play.0, "audio.play(6)"),
        ],
    );
}

#[test]
fn python_receiver_binding_does_not_search_for_any_import() {
    let yaml = WAIT.replace("pattern: 'time.sleep($DELAY)'", "kind: call");
    let source = r"import clock as t
from timer import sleep
t.sleep(1)
sleep(0)
t().sleep(2)
t.clock.sleep(4)
(t).sleep(5)
other.sleep(6)
";
    check_bindings(&yaml, source, &[("studio/imported-wait", "t.sleep(1)")]);
    // An unclassified use can also make the name uncertain for the whole scope.
    for source in [
        "import t\nt[0].sleep(3)",
        "import t\nother.sleep(t)",
        "time.sleep(1)",
        "import time\ntime = other\ntime.sleep(1)",
        "import time\nfrom x import *\ntime.sleep(1)",
        "import time\ntime.sleep(1)\nbroken(",
    ] {
        check_bindings(&yaml, source, &[]);
    }
}

#[test]
fn python_receiver_binding_rejects_unsupported_rules() {
    for yaml in [
        WAIT.replace(": import}", ": import, python_callee_binding: parameter}"),
        WAIT.replace(": import}", ": null}"),
        WAIT.replace(": import}", ": unknown}"),
        WAIT.replace("Python", "JavaScript"),
        WAIT.replace("pattern: 'time.sleep($DELAY)'", "kind: identifier"),
        format!("{WAIT}fix: 'wait($DELAY)'\n"),
    ] {
        assert!(SmellsLinter::from_yaml_str(&yaml).is_err(), "{yaml}");
    }
}

#[test]
fn syntax_consumers_publish_a_tree_but_the_fixture_oracle_does_not() {
    use ast_grep_language::SupportLang;
    use lintpile_syntax::FileGrammar;
    use std::borrow::Cow;
    let cfg = LintpileConfig::default();
    let rules = SmellsLinter::from_yaml_str(RULE).unwrap();
    let file = || {
        FileContext::from_bytes(
            "a.cpp".into(),
            "a.cpp".into(),
            b"void A::Tick(float dt) { FlushAsyncLoading(); }\n".to_vec(),
        )
    };
    // A different grammar is owned only if the first parse occupied the slot.
    let occupied =
        |ctx: &FileContext| matches!(ctx.parse(FileGrammar(SupportLang::C)), Some(Cow::Owned(_)));

    let examples = file();
    assert_eq!(crate::path_example_spans(&examples, &cfg), Some(Vec::new()));
    assert!(occupied(&examples));
    let comments = file();
    assert!(rules.suppressions(&comments, &cfg).is_some());
    assert!(occupied(&comments));
    let active = file();
    assert_eq!(rules.check_file(&active, &cfg).len(), 1);
    assert!(occupied(&active));
    let reference = file();
    assert_eq!(
        rules.check_file_unfiltered(&reference, &cfg).unwrap().len(),
        1
    );
    assert!(!occupied(&reference));
}
