use super::{command, fs, tempdir, Path, Value};
use ast_grep_language::SupportLang;
use lintpile_core::{file_id::SourceSuffix, FileContext, LintpileConfig};
use lintpile_syntax::language::detect_ast_lang;
use serde_json::json;

fn scan(root: &Path, workers: &str, second: &str, cached: bool) -> Value {
    let mut cmd = command(root);
    cmd.env("RAYON_NUM_THREADS", workers).args([
        "check", "--format", "json", "--shadow", second, "main.rs", "a.py",
    ]);
    if !cached {
        cmd.arg("--no-cache");
    }
    let output = cmd.output().expect("run lintpile");
    assert!(output.status.success(), "{cmd:?}: {output:?}");
    serde_json::from_slice(&output.stdout).expect("JSON report")
}

#[track_caller]
fn check_game(root: &Path, extra: &[&str], code: i32) -> Value {
    let args = [&["check", "--format", "json", "game.py"][..], extra].concat();
    super::run_json(root, &args, code)
}

#[test]
fn rule_occurrences_follow_consumed_suppressions_on_cache_hits() {
    let dir = super::project();
    let root = dir.path();
    let path = root.join("game.py");
    let scan = |extra: &[&str]| check_game(root, extra, 0);
    // Identical grants, length and aggregates. Only the consumed rule changes.
    for (source, id) in [
        ("breakpoint()\n", "smells/python-breakpoint"),
        ("x = 123456789", "files/final-newline"),
    ] {
        fs::write(
            &path,
            format!(
                "# lintpile-ignore-file[smells/python-breakpoint,files/final-newline]\n{source}"
            ),
        )
        .unwrap();
        for (extra, hits) in [(&[][..], 0), (&[], 1), (&["--no-cache"], 0)] {
            let report = scan(extra);
            let metrics = &report["metrics"];
            assert_eq!(metrics["cache_hits"], hits);
            assert_eq!(metrics["diagnostics_suppressed"], 1);
            assert_eq!(metrics["diagnostics_by_rule"], json!({}));
            assert_eq!(
                metrics["rule_occurrences"],
                json!({
                    (id): {"eligible":1,"suppressed":1,"baselined":0,"emitted":0}
                })
            );
        }
    }

    fs::write(
        &path,
        "# lintpile-ignore-file[smells/python-breakpoint]\nbreakpoint()\nbreakpoint()\n",
    )
    .unwrap();
    for hits in [0, 1] {
        let report = scan(&[]);
        let metrics = &report["metrics"];
        assert_eq!(metrics["cache_hits"], hits);
        assert_eq!(metrics["diagnostics_suppressed"], 2);
        assert_eq!(
            metrics["rule_occurrences"]["smells/python-breakpoint"]["suppressed"],
            2
        );
    }

    // Even with a matching analysis key, an aggregate-only entry cannot identify the rule.
    let cache = fs::read_dir(root.join(".cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut legacy: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
    legacy["entries"]["game.py"]
        .as_object_mut()
        .unwrap()
        .remove("suppressed_by_rule")
        .unwrap();
    fs::write(&cache, legacy.to_string()).unwrap();
    assert_eq!(scan(&[])["metrics"]["cache_misses"], 1);

    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n'smells/python-breakpoint'='off'\n",
    )
    .unwrap();
    assert_eq!(
        scan(&["--no-cache"])["metrics"]["rule_occurrences"],
        json!({})
    );
}

#[test]
fn rule_occurrences_recompute_duplicate_budgets_without_changing_eligibility() {
    let dir = super::project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        concat!(
            "[workspace]\ncache_dir='.cache'\n",
            "[rules]\n'smells/python-breakpoint'='warning'\n",
            "[policy]\nfail_on_categories=[]\nfail_on_severity='warning'\n",
            "[telemetry]\nenabled=true\njsonl_path='metrics.jsonl'\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("game.py"),
        concat!(
            "# lintpile-ignore-next-line[smells/python-breakpoint,files/final-newline]\n",
            "breakpoint()\nbreakpoint()\nbreakpoint()\nx=1",
        ),
    )
    .unwrap();
    let scan = |extra: &[&str], code| check_game(root, extra, code);
    let first = scan(&[], 1);
    let findings = &first["diagnostics"];
    let fingerprint = |i: usize| findings[i]["fingerprint"].as_str().unwrap();
    assert_eq!(fingerprint(0), fingerprint(1));
    assert_eq!(findings[0]["severity"], "warning");
    assert_eq!(findings[2]["rule_id"], "files/final-newline");
    for (calls, lines, code) in [(1, 0, 1), (0, 1, 1), (2, 1, 0)] {
        let budget = json!({"version":2,"fingerprints":{
            (fingerprint(0)): calls, (fingerprint(2)): lines
        }});
        fs::write(root.join("known.json"), budget.to_string()).unwrap();
        let warm = scan(&["--baseline", "known.json"], code);
        let bypass = scan(&["--baseline", "known.json", "--no-cache"], code);
        assert_eq!(warm["diagnostics"], bypass["diagnostics"]);
        assert_eq!(warm["metrics"]["cache_hits"], 1);
        let expected = json!({
            "smells/python-breakpoint": {"eligible":3,"suppressed":1,"baselined":calls,"emitted":2-calls},
            "files/final-newline": {"eligible":1,"suppressed":0,"baselined":lines,"emitted":1-lines}
        });
        for report in [warm, bypass] {
            let metrics = &report["metrics"];
            assert_eq!(metrics["rule_occurrences"], expected);
            assert_eq!(metrics["diagnostics_baselined"], calls + lines);
            assert_eq!(metrics["diagnostics_total"], 3 - calls - lines);
        }
        let log = fs::read_to_string(root.join("metrics.jsonl")).unwrap();
        let row: Value = serde_json::from_str(log.lines().next_back().unwrap()).unwrap();
        assert_eq!(row["rule_occurrences"], expected);
    }
}

#[test]
fn diagnostics_fixes_and_coverage_survive_cache_and_worker_changes() {
    // Independent caches give each worker count a cold start. Keep both across mutations.
    let projects = [("1", tempdir().unwrap()), ("4", tempdir().unwrap())];
    let policy = |limit| {
        format!("[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes={limit}\n")
    };
    for (_, dir) in &projects {
        let root = dir.path();
        fs::write(root.join("lintpile.toml"), policy(13)).unwrap();
        fs::write(root.join("a.py"), "breakpoint()\n").unwrap();
        fs::write(root.join("b.py"), "breakpoint()\n").unwrap();
        fs::write(root.join("main.rs"), "fn main() {}").unwrap();
    }

    let compare =
        |stage: &str, second: &str, labels: &[(&str, &str)], hits: usize, limit: usize| {
            let mut reference = None;
            for (workers, dir) in &projects {
                for (mode, expected_hits) in [("uncached", 0), ("first", hits), ("warm", 3)] {
                    let context = format!("{stage}, {workers} workers, {mode}");
                    let mut report = scan(dir.path(), workers, second, mode != "uncached");
                    assert_eq!(report["metrics"]["files_scanned"], 3, "{context}");
                    assert_eq!(report["metrics"]["cache_hits"], expected_hits, "{context}");
                    let diagnostics = report["diagnostics"].take();
                    let coverage = report["metrics"]["source_coverage"].take();
                    if let Some((ordered, source)) = &reference {
                        assert_eq!(&diagnostics, ordered, "{context}");
                        assert_eq!(&coverage, source, "{context}");
                    } else {
                        check_labels(&diagnostics, labels, &context);
                        assert_eq!(coverage["max_text_read_bytes"], limit, "{context}");
                        assert_eq!(
                            coverage["over_limit"],
                            if limit == 12 { 2 } else { 0 },
                            "{context}"
                        );
                        reference = Some((diagnostics, coverage));
                    }
                }
            }
        };

    let a = ("a.py", "smells/python-breakpoint");
    let b = ("b.py", "smells/python-breakpoint");
    let z = ("z.py", "smells/python-breakpoint");
    let rust = ("main.rs", "files/final-newline");
    compare("initial", "b.py", &[a, b, rust], 0, 13);
    for (_, dir) in &projects {
        // A narrower check must not evict main.rs: the next scan still expects two hits.
        super::run(dir.path(), &["check", "--shadow", "a.py"], 0);
        fs::write(dir.path().join("b.py"), "print(12345)\n").unwrap();
    }
    compare("same-size edit", "b.py", &[a, rust], 2, 13);
    for (_, dir) in &projects {
        fs::write(dir.path().join("b.py"), "breakpoint()\n").unwrap();
    }
    compare("restore", "b.py", &[a, b, rust], 2, 13);
    for (_, dir) in &projects {
        fs::rename(dir.path().join("b.py"), dir.path().join("z.py")).unwrap();
    }
    compare("rename", "z.py", &[a, rust, z], 2, 13);
    for (_, dir) in &projects {
        let disabled = policy(13) + "[rules]\n'smells/python-breakpoint'='off'\n";
        fs::write(dir.path().join("lintpile.toml"), disabled).unwrap();
    }
    compare("disable rule", "z.py", &[rust], 0, 13);
    for (_, dir) in &projects {
        fs::write(dir.path().join("lintpile.toml"), policy(12)).unwrap();
    }
    compare("lower source limit", "z.py", &[rust], 0, 12);
}

// Agreement alone could hide an identical bug in all six executions.
fn check_labels(diagnostics: &Value, labels: &[(&str, &str)], context: &str) {
    let findings = diagnostics.as_array().expect("ordered diagnostics");
    assert_eq!(findings.len(), labels.len(), "{context}");
    for (finding, &(path, rule)) in findings.iter().zip(labels) {
        assert_eq!(finding["location"]["path"], path, "{context}");
        assert_eq!(finding["rule_id"], rule, "{context}");
        if path == "main.rs" {
            assert_eq!(
                finding["fix"]["edits"],
                json!([{"span":{"start":12,"end":12},"replacement":"\n"}]),
                "{context}"
            );
        }
    }
}

#[cfg(feature = "unreal")]
#[test]
fn unreal_assertion_layout_survives_discovery_and_cache() {
    let dir = super::project();
    let root = dir.path();
    let file = root.join("case.cpp");
    let source = "void f() {\n    checkSlow /* gap */ (\n        ++Count > 0);\n}\n";
    fs::write(&file, source).unwrap();
    let check = || {
        let report = super::run(
            root,
            &["check", "case.cpp", "--format", "json", "--shadow"],
            0,
        );
        let parsed: Value = serde_json::from_str(&report).unwrap();
        parsed["diagnostics"].as_array().unwrap().to_owned()
    };
    assert_eq!(check(), Vec::<Value>::new());
    fs::write(root.join("Game.uproject"), r#"{"EngineAssociation":"5.5"}"#).unwrap();
    let hits = check();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["rule_id"], "unreal/cpp-check-side-effect");
    assert_eq!(
        hits[0]["location"]["line_col"],
        serde_json::json!({"line":3,"column":9})
    );
    assert_eq!(hits, check());
    assert_eq!(fs::read(&file).unwrap(), source.as_bytes());

    let queue = "#include <Containers/Queue.h>\nvoid f(TQueue<int>& q, int& n) {\n    checkSlow(++n);\n    checkSlow(q.Dequeue(n));\n}\n";
    fs::write(&file, queue).unwrap();
    let hits = check();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[1]["rule_id"], "unreal/cpp-check-side-effect");
    assert_ne!(hits[0]["fingerprint"], hits[1]["fingerprint"]);
    let message = hits[1]["message"].as_str().unwrap();
    assert!(message.contains("TQueue::Dequeue") && message.contains("DO_GUARD_SLOW"));
    assert!(hits[1]["fix"].is_null());
    assert_eq!(hits, check());
    assert_eq!(fs::read(file).unwrap(), queue.as_bytes());
}

#[cfg(feature = "unreal")]
#[test]
fn text_spans_select_complete_characters_across_packs() {
    let dir = super::project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[targets]\nunreal='5.5'\n[linters.yaml.smells]\nmax_class_methods=1\nmax_cognitive_complexity=1\n").unwrap();
    for ch in ['x', 'é', '界', '🎮'] {
        let cases = [
            (
                "class.py",
                "class C: #",
                "    def a(self): pass\n    def b(self): pass",
                "smells/god-class",
            ),
            (
                "function.py",
                "def f(): #",
                "    if a:\n        if b: pass",
                "smells/cognitive-complexity",
            ),
            (
                "branch.py",
                "if k == 'a': #",
                "    pass\nelif k == 'b': pass\nelif k == 'c': pass\nelif k == 'd': pass",
                "smells/stringly-typed-branching",
            ),
        ];
        for (file, header, body, _) in cases {
            fs::write(root.join(file), format!("{header:.<59}{ch}\n{body}\n")).unwrap();
        }
        fs::write(
            root.join("broken.xml"),
            format!("<BuildGraph Name={ch} />\n"),
        )
        .unwrap();
        for _ in 0..2 {
            let report = super::run(root, &["check", "--format", "json", "--shadow"], 0);
            let parsed: Value = serde_json::from_str(&report).unwrap();
            let hits = parsed["diagnostics"].as_array().unwrap();
            let mut expected = std::collections::BTreeSet::from([
                "class.py",
                "function.py",
                "branch.py",
                "broken.xml",
            ]);
            for hit in hits {
                let loc = &hit["location"];
                let file = loc["path"].as_str().unwrap();
                assert!(expected.remove(file), "unexpected or duplicate: {hit}");
                let text = fs::read_to_string(root.join(file)).unwrap();
                let span: lintpile_core::Span =
                    serde_json::from_value(loc["span"].clone()).unwrap();
                let snippet = text.get(span.start..span.end).expect("valid UTF-8 range");
                if file == "broken.xml" {
                    assert_eq!(hit["rule_id"], "unreal/buildgraph-xml-error");
                    assert_eq!(snippet, ch.to_string());
                } else {
                    let (_, _, _, rule) = cases.iter().find(|case| case.0 == file).unwrap();
                    assert_eq!(hit["rule_id"], *rule);
                    assert_eq!(snippet, &text[..if ch.is_ascii() { 60 } else { 59 }]);
                }
            }
            assert!(expected.is_empty(), "missing: {expected:?}");
        }
    }
}

#[test]
fn only_cache_eligible_checks_prefetch_the_executable() {
    let dir = super::project();
    let root = dir.path();
    let git = super::init_git(root);
    fs::write(root.join("main.py"), "pass\n").unwrap();
    git(&["add", "main.py", "lintpile.toml"]);
    let check = |args: &[&str], expected| {
        let trace_dir = tempdir().unwrap();
        let trace = trace_dir.path().join("trace.json");
        let output = command(root)
            .env("LINTPILE_LOG", "info")
            .env("RAYON_NUM_THREADS", "1")
            .arg("--trace-perf")
            .arg(&trace)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        let events: Vec<Value> = serde_json::from_slice(&fs::read(&trace).unwrap()).unwrap();
        let spans = events
            .iter()
            .filter(|event| event["ph"] == "B" && event["name"] == "lintpile::executable_prefetch")
            .count();
        assert_eq!(spans, expected, "{args:?}");
    };
    check(&["check", "main.py"], 1);
    check(&["check", "--no-cache", "main.py"], 0);
    check(&["check", "--config", "lintpile.toml", "--staged"], 0);
    check(&["fix", "--dry-run", "main.py"], 0);
    fs::write(root.join("lintpile.toml"), "[workspace]\ncache=false\n").unwrap();
    check(&["check", "main.py"], 0);
}

struct Route<'a> {
    grammar: [Option<SupportLang>; 2],
    blocked: bool,
    text: &'a str,
    labels: &'a [(&'a str, &'a str)],
}

// Use the same two paths and cache across a same-size edit and restoration.
// Both files get identical bytes. The labels, not the uncached run alone,
// establish which checks should actually fire at each path.
fn check_routes(
    files: [(&str, Option<SourceSuffix>); 2],
    probes: &[(&str, &[u8])],
    first: &Route<'_>,
    second: &Route<'_>,
) {
    let paths = files.map(|(path, suffix)| {
        assert_eq!(SourceSuffix::from_path(path), suffix, "{path}");
        path
    });
    assert_eq!(first.text.len(), second.text.len());
    let config = format!(
        "[workspace]\nvcs='git'\ncache_dir='.cache'\ninclude=['{}','{}']\n\
         [policy]\nfail_on_categories=[]\nfail_on_severity='error'\n\
         [linters.yaml.smells]\ndetect_clones=true\n",
        paths[0], paths[1]
    );
    let repo = super::TestRepo::new(probes);
    repo.write_files(&[("lintpile.toml", config.as_bytes())]);
    repo.git(&["add", "."]);
    repo.commit_fixture("routing policy");
    for (current, opposite) in [(first, second), (second, first), (first, second)] {
        let write = |text: &str| repo.write_files(&paths.map(|path| (path, text.as_bytes())));
        // Check the public grammar selector separately from the rules that fire.
        for (path, expected) in paths.into_iter().zip(current.grammar) {
            let file =
                FileContext::from_bytes(path.into(), path.into(), current.text.as_bytes().to_vec());
            assert_eq!(
                detect_ast_lang(&file, &LintpileConfig::default()),
                expected,
                "{path}"
            );
        }
        write(current.text);
        repo.git(&["add", "--", paths[0], paths[1]]);
        for path in paths {
            assert_eq!(
                repo.git_bytes(&["cat-file", "blob", &format!(":{path}")]),
                current.text.as_bytes()
            );
        }
        let check = |args: &[&str], hits| {
            let args = [&["check", "--require-source", "--format", "json"][..], args].concat();
            let data = super::run_json(repo.root(), &args, i32::from(current.blocked));
            let m = &data["metrics"];
            assert_eq!(m["files_scanned"], 2);
            assert_eq!(m["cache_hits"], hits);
            assert_eq!(
                m["enforcement"],
                if current.blocked { "block" } else { "pass" }
            );
            (data["diagnostics"].clone(), m["source_coverage"].clone())
        };
        let reference = check(&["--no-cache"], 0);
        check_labels(&reference.0, current.labels, paths[0]);
        // Embedded checks have no implicit VCS or disk cache. Compare the
        // ordered diagnostics and coverage before changing working bytes.
        let report = lintpile::Check::new(repo.root().to_str().expect("UTF-8 fixture"))
            .gate(lintpile::Gate {
                require_source: true,
                ..Default::default()
            })
            .run()
            .expect("embedded check");
        assert_eq!(report.metrics.files_scanned, 2);
        assert_eq!(
            json!(report.metrics.enforcement),
            if current.blocked { "block" } else { "pass" }
        );
        assert_eq!(
            (
                json!(report.diagnostics),
                json!(report.metrics.source_coverage)
            ),
            reference
        );
        for key in [
            "over_limit",
            "binary",
            "invalid_utf8",
            "symlink",
            "partial_inventories",
        ] {
            assert_eq!(reference.1[key], 0, "{key}");
        }
        assert_eq!(check(&[], 0), reference);
        assert_eq!(check(&[], 2), reference);
        write(opposite.text);
        assert_eq!(check(&["--staged"], 0), reference);
    }
}

fn clone_body() -> String {
    use std::fmt::Write;
    // Keep enough control flow for the clone pass independently of the parser.
    let mut body = String::new();
    for i in 0..10 {
        writeln!(body, "if (active{i}) tick({i}); else reset({i});").expect("format clone fixture");
    }
    body
}

#[test]
fn tsx_routes_follow_the_snapshot_not_the_extension() {
    let body = clone_body();
    let xml = format!("<?xml version=\"1.0\"?>  \n<tileset><!--\n{body}--></tileset>\n");
    let jsx = format!("<tileset />;\n{body}");
    let jsx = format!("{jsx: <width$}\n", width = xml.len() - 1);
    check_routes(
        [("A.tsx", Some(SourceSuffix::Tsx)), ("B.tsx", Some(SourceSuffix::Tsx))],
        // Match the syntax root even under error recovery. Looking for a call
        // inside the XML comment stays quiet even if TSX parsing ran by mistake.
        &[(
            "rules/tsx.yaml",
            b"id: test/tsx\nlanguage: Tsx\nseverity: error\nmessage: TSX selected\nrule: {kind: program}\n",
        )],
        &Route {
            grammar: [None; 2],
            blocked: false,
            text: &xml,
            labels: &[
                ("A.tsx", "files/no-trailing-whitespace"),
                ("B.tsx", "files/no-trailing-whitespace"),
            ],
        },
        &Route {
            grammar: [Some(SupportLang::Tsx); 2],
            blocked: true,
            text: &jsx,
            labels: &[
                ("A.tsx", "test/tsx"),
                ("A.tsx", "files/no-trailing-whitespace"),
                ("B.tsx", "smells/duplicate-code-clone"),
                ("B.tsx", "test/tsx"),
                ("B.tsx", "files/no-trailing-whitespace"),
            ],
        },
    );
}

#[test]
fn only_the_extensionless_sibling_depends_on_the_versioned_shebang() {
    python_routes("#!/usr/bin/env -S python3", " -u");
}

#[test]
fn interpreter_token_can_cross_the_format_probe_boundary() {
    // Both 8 KiB prefixes end in a valid interpreter. Neither a positive
    // nor a negative routing decision is justified until the token ends.
    let prefix = format!("#!{:>8190}", "python3");
    assert_eq!(prefix.len(), 8192);
    python_routes(&prefix, "");
}

fn python_routes(prefix: &str, flags: &str) {
    const ID: &str = "smells/python-breakpoint";
    check_routes(
        [("export", None), ("export.py", Some(SourceSuffix::Python))],
        &[],
        &Route {
            grammar: [Some(SupportLang::Python); 2],
            blocked: true,
            text: &format!("{prefix}.12{flags}\nbreakpoint()\n"),
            labels: &[("export", ID), ("export.py", ID)],
        },
        &Route {
            grammar: [None, Some(SupportLang::Python)],
            blocked: true,
            text: &format!("{prefix}.xx{flags}\nbreakpoint()\n"),
            labels: &[("export.py", ID)],
        },
    );
}

#[test]
fn clone_candidates_include_cpp_headers_but_not_all_cpp_tagged_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let body = format!("void update() {{\n{}}}\n", clone_body());
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml.smells]\ndetect_clones=true\n",
    )
    .unwrap();
    fs::write(root.join("A.hpp"), &body).unwrap();
    let scan = |path: &str, text: &str| {
        fs::write(root.join(path), text).unwrap();
        let report = super::run_json(
            root,
            &["check", "--no-cache", "--format", "json", "A.hpp", path],
            0,
        );
        assert_eq!(report["metrics"]["files_scanned"], 2);
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule_id"] == "smells/duplicate-code-clone")
            .cloned()
            .collect::<Vec<_>>()
    };
    for path in ["B.hh", "B.hxx", "Mixed.HxX", "B.cpp"] {
        let hits = scan(path, &body);
        assert_eq!(hits.len(), 1, "{path}");
        assert_eq!(hits[0]["location"]["path"], path);
        assert_eq!(hits[0]["related"][0]["location"]["path"], "A.hpp");
        assert_eq!(scan(path, "void update() {}\n"), Vec::<Value>::new());
    }
    for path in ["B.inl", "B.mm", "B.prefab", "B.weird"] {
        assert!(scan(path, &body).is_empty(), "{path}");
    }
}

#[test]
fn cpp_header_route_survives_whitespace_changes() {
    let labels = [
        ("Game.h", "smells/cpp-empty-catch"),
        ("Game.hpp", "smells/duplicate-code-clone"),
        ("Game.hpp", "smells/cpp-empty-catch"),
    ];
    let space = "class Game { void tick() { try { throw 1; } catch (...) {} } };\n".to_owned()
        + "void update() {\n"
        + &clone_body()
        + "}\n";
    check_routes(
        [
            ("Game.h", Some(SourceSuffix::CppCandidate)),
            ("Game.hpp", Some(SourceSuffix::CppCandidate)),
        ],
        &[],
        &Route {
            grammar: [Some(SupportLang::Cpp); 2],
            text: &space,
            labels: &labels,
            blocked: false,
        },
        &Route {
            grammar: [Some(SupportLang::Cpp); 2],
            text: &space.replace("class ", "class\t"),
            labels: &labels,
            blocked: false,
        },
    );
}

#[test]
fn c_header_route_ignores_qualification_inside_a_comment() {
    const ID: &str = "test/c-call";
    let labels = [("Game.c", ID), ("Game.h", ID)];
    let plain = "void EXPECT_EQ(int,int);\nvoid run(int x) { EXPECT_EQ(x, x); } // --\n";
    check_routes(
        [("Game.c", Some(SourceSuffix::C)), ("Game.h", Some(SourceSuffix::CppCandidate))],
        &[(
            "rules/c.yaml",
            b"id: test/c-call\nlanguage: C\nseverity: warning\nmessage: C call\nrule: {pattern: 'EXPECT_EQ($A, $B)'}\n",
        )],
        &Route {
            grammar: [Some(SupportLang::C); 2],
            text: plain,
            labels: &labels,
            blocked: false,
        },
        &Route {
            grammar: [Some(SupportLang::C); 2],
            text: &plain.replace("--", "::"),
            labels: &labels,
            blocked: false,
        },
    );
}

fn script_scan(root: &Path, args: &[&str], parses: usize) -> Value {
    projection_scan(root, args, parses, "lintpile::script_projection")
}

fn projection_scan(root: &Path, args: &[&str], parses: usize, span: &str) -> Value {
    let dir = tempdir().expect("trace directory");
    let trace = dir.path().join("trace.json");
    let result = command(root)
        .env("LINTPILE_LOG", "info")
        .env("RAYON_NUM_THREADS", "1")
        .arg("--trace-perf")
        .arg(&trace)
        .args(["check", "--shadow", "--format", "json"])
        .args(args)
        .output()
        .expect("run traced scan");
    assert!(result.status.success(), "{result:?}");
    let events: Vec<Value> =
        serde_json::from_slice(&fs::read(trace).expect("read trace")).expect("trace JSON");
    assert_eq!(
        events
            .iter()
            .filter(|e| e["ph"] == "B" && e["name"] == span)
            .count(),
        parses
    );
    serde_json::from_slice(&result.stdout).expect("report JSON")
}

#[test]
fn script_observations_cross_processes_without_caching_inventory_decisions() {
    let dir = super::project();
    let root = dir.path();
    let policy = root.join("lintpile.toml");
    let base="[workspace]\ncache_dir='.cache'\ncache_script_calls=true\n[linters.identifiers.moves]\ncatalog={path='moves.json',field='id'}\ncalls=[{path='game.py',function='read'},{path='game.py',function='write'}]\n";
    let state =
        "[linters.state_keys.quest]\nsources=['game.py']\nreaders=['read']\nwriters=['write']\n";
    let file = root.join("game.py");
    let catalog = root.join("moves.json");
    let source =
        "def level(read):\n    read('jump_heavy')\n    write('jump_heavy')\nwrite('jump_haevy')\n";
    fs::write(&file, source).unwrap();
    fs::write(&catalog, "{\"id\":\"jump_haevy\"}\n").unwrap();
    fs::write(&policy, base).unwrap();
    let check = |expected| {
        let cached = script_scan(root, &["game.py"], expected);
        let fresh = script_scan(root, &["game.py", "--no-cache"], 1);
        assert_eq!(cached["diagnostics"], fresh["diagnostics"]);
        for key in ["files_scanned", "source_coverage", "rule_occurrences"] {
            assert_eq!(cached["metrics"][key], fresh["metrics"][key]);
        }
        cached["metrics"]["diagnostics_by_rule"].clone()
    };
    assert_eq!(check(1), json!({}));
    fs::write(&policy, format!("{base}{state}")).unwrap();
    assert_eq!(check(0), json!({}));
    let old = fs::metadata(&file).unwrap().modified().unwrap();
    fs::write(
        &file,
        source.replace("write('jump_heavy')", "write('jump_haevy')"),
    )
    .unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(check(1), json!({"state-keys/possible-typo":1}));
    assert_eq!(check(0), json!({"state-keys/possible-typo":1}));
    fs::write(&catalog, "{\"id\":\"other_item\"}\n").unwrap();
    assert_eq!(
        check(0),
        json!({"state-keys/possible-typo":1,"identifiers/unknown":1})
    );
    fs::write(
        &policy,
        format!("{base}{state}").replace("readers=['read']", "readers=['query']"),
    )
    .unwrap();
    assert_eq!(check(1), json!({"identifiers/unknown":1}));
    fs::write(
        &file,
        "read('jump_heavy')\nwrite(key)\nwrite('jump_haevy')\n",
    )
    .unwrap();
    fs::write(&policy, format!("{base}{state}")).unwrap();
    assert_eq!(check(1)["state-keys/possible-typo"], Value::Null);
    assert_eq!(check(0)["state-keys/possible-typo"], Value::Null);
}

#[test]
fn script_calls_follow_companions_but_not_staged_or_corrupt_cache_data() {
    let dir = super::project();
    let root = dir.path();
    let git = super::init_git(root);
    let policy = root.join("lintpile.toml");
    let config="[workspace]\ncache_dir='.cache'\ncache_script_calls=true\n[linters.state_keys.quest]\nsources=['game.py','writer.py']\nreaders=['read']\nwriters=['write']\n";
    fs::write(&policy, config).unwrap();
    fs::write(
        root.join("game.py"),
        "read('jump_heavy')\nwrite('jump_haevy')\n",
    )
    .unwrap();
    let companion = root.join("writer.py");
    fs::write(&companion, "write('jump_heavy')\n").unwrap();
    let args = ["game.py"];
    assert_eq!(script_scan(root, &args, 2)["diagnostics"], json!([]));
    let cache = fs::read_dir(root.join(".cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut stored: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
    let blob = stored["script_calls"].as_str().unwrap();
    assert!(!blob.contains("jump_heavy"));
    stored["script_calls"] = json!(format!("{}{{}}", &blob[..64]));
    fs::write(&cache, serde_json::to_vec(&stored).unwrap()).unwrap();
    assert_eq!(script_scan(root, &args, 2)["diagnostics"], json!([]));
    git(&["add", "lintpile.toml", "game.py", "writer.py"]);
    fs::write(&companion, "# removed\n").unwrap();
    let typo = script_scan(root, &args, 1);
    assert_eq!(
        typo["metrics"]["diagnostics_by_rule"]["state-keys/possible-typo"],
        1
    );
    let before = fs::read(&cache).unwrap();
    let staged = script_scan(root, &["--staged"], 2);
    assert_eq!(staged["diagnostics"], json!([]));
    assert_eq!(before, fs::read(&cache).unwrap());
    fs::remove_file(&companion).unwrap();
    assert_eq!(script_scan(root, &args, 0)["diagnostics"], json!([]));
    fs::write(&companion, "write('jump_heavy')\n").unwrap();
    assert_eq!(script_scan(root, &args, 1)["diagnostics"], json!([]));
    fs::write(&companion, "write(\n").unwrap();
    for _ in 0..2 {
        let report = script_scan(root, &args, 1);
        assert_eq!(
            report["metrics"]["diagnostics_by_rule"]["state-keys/possible-typo"],
            Value::Null
        );
    }
    fs::write(&policy, config.replace("cache_script_calls=true", "")).unwrap();
    for _ in 0..2 {
        script_scan(root, &args, 2);
        let disk: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
        assert!(disk.get("script_calls").is_none());
    }
}

#[test]
fn package_projection_reuses_imports_not_edges_or_policy() {
    use lintpile_test_support::unreal::build_synthetic_ue5_uasset as asset;
    const A: &str = "Content/A.uasset";
    const B: &str = "Content/B.umap";
    const CYCLE: &str = "unreal/uasset-circular-reference";
    const BUDGET: &str = "unreal/uasset-excessive-hard-refs";
    let dir = super::project();
    let root = dir.path();
    let git = super::init_git(root);
    let policy = root.join("lintpile.toml");
    let config = "[workspace]\ncache_dir='.cache'\ncache_package_imports=true\n[targets]\nunreal='5.5'\n[linters.unreal]\nuasset_max_hard_imports=1\n";
    fs::write(&policy, config).unwrap();
    fs::create_dir(root.join("Content")).unwrap();
    let a = asset("/Game/A", &["/Game/B", "PrivateUnusedName"], &[(-1, 0)]);
    let b = asset("/Game/B", &["/Game/A"], &[(-1, 0)]);
    let other = asset("/Game/B", &["/Game/C"], &[(-1, 0)]);
    assert_eq!(b.len(), other.len());
    fs::write(root.join(A), &a).unwrap();
    let companion = root.join(B);
    fs::write(&companion, &b).unwrap();
    git(&["add", "lintpile.toml", A, B]);
    let scan =
        |args: &[&str], parses| projection_scan(root, args, parses, "lintpile::package_imports");
    let compare = |parses, files| {
        let warm = scan(&[A], parses);
        let fresh = scan(&[A, "--no-cache"], files);
        assert_eq!(warm["diagnostics"], fresh["diagnostics"]);
        assert_eq!(
            warm["metrics"]["source_coverage"],
            fresh["metrics"]["source_coverage"]
        );
        warm["metrics"]["diagnostics_by_rule"].clone()
    };
    assert_eq!(compare(2, 2)[CYCLE], 1);
    assert_eq!(compare(0, 2)[CYCLE], 1);
    fs::write(&policy, config.replace("imports=1", "imports=0")).unwrap();
    assert_eq!(compare(0, 2)[BUDGET], 1);
    let file = fs::read_dir(root.join(".cache"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut disk: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let blob = disk["package_imports"].as_str().unwrap();
    assert!(blob.contains("/Game/A") && !blob.contains("PrivateUnusedName"));
    disk["package_imports"] = json!(blob.replace("/Game/A", "/Game/C"));
    fs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
    assert_eq!(compare(2, 2)[CYCLE], 1);

    fs::write(&companion, other).unwrap();
    assert!(compare(1, 2)[CYCLE].is_null());
    let before = fs::read(&file).unwrap();
    assert_eq!(
        scan(&["--staged"], 2)["metrics"]["diagnostics_by_rule"][CYCLE],
        1
    );
    assert_eq!(before, fs::read(&file).unwrap());
    fs::remove_file(&companion).unwrap();
    assert!(compare(0, 1)[CYCLE].is_null());
    fs::write(&companion, &b).unwrap();
    assert_eq!(compare(1, 2)[CYCLE], 1);
    fs::write(&companion, &b[..b.len() - 1]).unwrap();
    for _ in 0..2 {
        assert!(compare(1, 2)[CYCLE].is_null());
    }
    fs::write(&policy, config.replace("cache_package_imports=true", "")).unwrap();
    compare(2, 2);
    let disk: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert!(disk.get("package_imports").is_none());
}

#[test]
fn windowed_python_tools_follow_source_routing_not_archive_names() {
    check_routes(
        [
            ("export.pyw", Some(SourceSuffix::Python)),
            ("export.pyz", None),
        ],
        &[],
        &Route {
            grammar: [Some(SupportLang::Python), None],
            text: "breakpoint()\n",
            blocked: true,
            labels: &[("export.pyw", "smells/python-breakpoint")],
        },
        &Route {
            grammar: [Some(SupportLang::Python), None],
            text: "print('abc')\n",
            blocked: false,
            labels: &[],
        },
    );
}

#[cfg(feature = "unreal")]
#[test]
fn selected_package_extraction_follows_effective_tag_and_id_demand() {
    let path = "Content/Broken.uasset";
    let dir = super::project_with(&[(path, [0; 512])]);
    let root = dir.path();
    let scan = |extra: &str, parses| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[targets]\nunreal='5.5'\n[rule_tags]\nuasset='off'\n{extra}"),
        )
        .unwrap();
        let report = projection_scan(
            root,
            &[path, "--no-cache"],
            parses,
            "lintpile::package_imports",
        );
        assert_eq!(report["metrics"]["files_scanned"], 1);
        report
    };
    let off = scan("", 0);
    let validate = scan("[rules]\n'unreal/uasset-invalid-header'='hint'\n", 1);
    assert_eq!(
        validate["diagnostics"][0]["rule_id"],
        "unreal/uasset-invalid-header"
    );
    assert_eq!(validate["diagnostics"][0]["severity"], "hint");
    assert_eq!(
        off["metrics"]["source_coverage"],
        validate["metrics"]["source_coverage"]
    );
    let cycle = scan("[rules]\n'unreal/uasset-circular-reference'='hint'\n", 1);
    assert_eq!(cycle["diagnostics"], off["diagnostics"]);
    assert_eq!(off["metrics"]["source_coverage"]["partial_inventories"], 0);
    assert_eq!(
        cycle["metrics"]["source_coverage"]["partial_inventories"],
        1
    );
}
