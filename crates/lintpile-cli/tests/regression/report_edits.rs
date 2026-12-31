//! A result consumer can apply one suggestion, not necessarily the CLI batch.
use super::{rule, run, run_json, TestRepo, Value};
use std::fs;

const CONFIG: &[u8] =
    b"[workspace]\nvcs='git'\n[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n";

fn staged(file: &str, input: &str, yaml: &str) -> TestRepo {
    let repo = TestRepo::new(&[("lintpile.toml", CONFIG)]);
    repo.git(&["add", "."]);
    repo.commit_fixture("policy");
    repo.write_files(&[
        (file, input.as_bytes()),
        ("rules/demo.yaml", yaml.as_bytes()),
    ]);
    repo.git(&["add", "."]);
    repo
}

fn results(repo: &TestRepo, scope: &str) -> Vec<Value> {
    let log = run_json(repo.root(), &["check", "--format", "sarif", scope], 0);
    log["runs"][0]["results"]
        .as_array()
        .expect("results")
        .clone()
}

#[test]
fn rust_replacements_pass_the_guard_on_the_checked_bytes() {
    let yaml = rule("strip", "dbg!($$$EXPR)", "$$$EXPR").replace("Python", "Rust");
    for (args, accepted) in [
        ("1", true),
        ("1,", false),
        ("1, 2", false),
        ("(1, 2)", true),
    ] {
        let source = format!("fn main() {{ let _x = dbg!({args}); }}\n");
        let repo = staged("tool.rs", &source, &yaml);
        let opposite = if accepted { "1, 2" } else { "1" };
        let working = source.replace(args, opposite);
        repo.write_files(&[("tool.rs", working.as_bytes())]);
        let hits = results(&repo, "--staged");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["ruleId"], "test/strip");
        if accepted {
            assert_eq!(
                hits[0]["fixes"][0]["artifactChanges"],
                serde_json::json!([{
                    "artifactLocation": {"uri":"tool.rs"},
                    "replacements":[{"deletedRegion":{"byteOffset":21,"byteLength":6+args.len()},
                    "insertedContent":{"text":args}}]
                }])
            );
        } else {
            assert!(hits[0].get("fixes").is_none(), "{args}");
        }
        assert_eq!(
            results(&repo, "tool.rs")[0].get("fixes").is_some(),
            !accepted
        );
        assert_eq!(
            fs::read(repo.root().join("tool.rs")).unwrap(),
            working.as_bytes()
        );
    }
}

#[test]
fn separate_results_cannot_borrow_each_others_parentheses() {
    for (lhs, rhs, want) in [
        ("($A", "$A)", [false, false]),
        ("$A", "$A", [true, true]),
        ("($A", "$A", [false, true]),
        ("$A", "$A)", [true, false]),
    ] {
        let yaml = format!(
            "{}---\n{}",
            rule("left", "left($A)", lhs),
            rule("right", "right($A)", rhs)
        );
        let input = "# café\nscore = left(1) + right(2)\n";
        let repo = staged("score.py", input, &yaml);
        let hits = results(&repo, "score.py");
        assert_eq!(hits.len(), 2);
        for ((hit, id), offer) in hits.iter().zip(["test/left", "test/right"]).zip(want) {
            assert_eq!(hit["ruleId"], id);
            assert_eq!(hit.get("fixes").is_some(), offer, "{lhs} {rhs}");
        }
        let status = if want[0] == want[1] { 0 } else { 2 };
        let log = run(
            repo.root(),
            &["fix", "--format", "agent", "score.py"],
            status,
        );
        let expected = match want {
            [false, false] => "# café\nscore = (1 + 2)\n",
            [true, true] => "# café\nscore = 1 + 2\n",
            _ => {
                assert!(log.contains("syntax_regression"));
                input
            }
        };
        assert_eq!(
            fs::read(repo.root().join("score.py")).unwrap(),
            expected.as_bytes()
        );
    }
}

#[test]
fn cached_and_indexed_counts_ignore_inert_matches() {
    let yaml = rule("space", "score($A)", "score($A)");
    let input = "score( 1 )\nscore(2)\n";
    let repo = staged("score.py", input, &yaml);
    let check = |format| run_json(repo.root(), &["check", "--format", format, "score.py"], 0);
    for count in [1, 0] {
        let log = check("agent");
        assert_eq!(log["summary"]["fixable_safe"], count);
        assert_eq!(log["findings"].as_array().unwrap().len(), 2);
        let hits = results(&repo, "score.py");
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits.iter().filter(|r| r.get("fixes").is_some()).count(),
            count
        );
        let json = check("json");
        assert_eq!(json["metrics"]["cache_hits"], 1);
        assert_eq!(json["diagnostics"][1]["fix"]["safety"], "safe");
        assert_eq!(json["diagnostics"][1]["fix_withheld"], "unchanged");
        run(repo.root(), &["fix", "score.py"], 0);
        assert_eq!(
            fs::read(repo.root().join("score.py")).unwrap(),
            b"score(1)\nscore(2)\n"
        );
    }
    let hits = results(&repo, "--staged");
    assert!(hits[0].get("fixes").is_some());
    assert!(hits[1].get("fixes").is_none());
}
