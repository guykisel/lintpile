use lintpile_core::{
    FileContext,
    FixSafety::{Safe, Unsafe},
    Linter, LintpileConfig, Span, TextEdit,
};
use lintpile_test_support::{
    assert_proposals,
    Proposal::{Absent, Exact, Kind},
};

use crate::SmellsLinter;

#[test]
fn comments_and_missing_bindings_only_downgrade_their_own_match() {
    let yaml = r"
id: probe/read
language: Rust
severity: warning
message: Use read
rule:
  any:
    - pattern: show($FIELD)
    - pattern: view($OTHER)
fix: read($FIELD)
lintpile:
  safety: safe
";
    let path = "hud.rs";
    let source = "fn hud(){ show(x); show(/*é*/x); view(x); }";
    let ctx = FileContext::from_bytes(path.into(), path.into(), source.as_bytes().to_vec());
    let check = |rule| {
        SmellsLinter::from_yaml_str(rule)
            .unwrap()
            .check_file(&ctx, &LintpileConfig::default())
    };
    let first = Span::new(10, 17);
    let comment = Span::new(19, 32);
    let missing = Span::new(34, 41);
    let read = |span| TextEdit {
        span,
        replacement: "read(x)".into(),
    };
    assert_proposals(
        &check(yaml),
        path,
        "probe/read",
        &[
            (first, Exact(Safe, &[read(first)])),
            (comment, Exact(Unsafe, &[read(comment)])),
            (missing, Kind(Unsafe)),
        ],
    );
    let detection = yaml.split_once("fix:").unwrap().0;
    assert_proposals(
        &check(detection),
        path,
        "probe/read",
        &[(first, Absent), (comment, Absent), (missing, Absent)],
    );
}
