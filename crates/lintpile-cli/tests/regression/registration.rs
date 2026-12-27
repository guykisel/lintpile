//! Join real CLI diagnostics to the public catalog, not to a second list of IDs.
use super::{fs, project, run, Path, Value};

pub(super) fn catalog(root: &Path) -> Vec<Value> {
    serde_json::from_str(&run(root, &["rules", "--format", "json"], 0)).expect("rules JSON")
}

// Check uniqueness before comparing owners: filtering by owner would hide collisions.
pub(super) fn registration<'a>(rules: &'a [Value], diagnostic: &Value) -> &'a Value {
    let id = diagnostic["rule_id"].as_str().expect("diagnostic rule ID");
    let matches: Vec<_> = rules.iter().filter(|r| r["id"] == id).collect();
    assert_eq!(matches.len(), 1, "expected exactly one registration: {id}");
    let rule = matches[0];
    for key in ["linter", "category", "confidence"] {
        assert_eq!(
            rule[key],
            diagnostic[key].as_str().expect(key),
            "{id}: {key}"
        );
    }
    // A rule may decline an edit or vary severity by input.
    if !diagnostic["fix"].is_null() {
        assert_eq!(rule["fixable"], true, "{id} offered an undeclared fix");
    }
    rule
}

#[test]
fn bom_registration_allows_withholding_an_edit_for_utf16() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("utf8.cs"), b"\xef\xbb\xbfA\n").unwrap();
    fs::write(root.join("utf16.cs"), b"\xff\xfeA\0\n\0").unwrap();
    let rules = catalog(root);
    let report: Value = serde_json::from_str(&run(
        root,
        &["check", "--no-cache", "--shadow", "--format", "json"],
        0,
    ))
    .unwrap();
    let mut paths = Vec::new();
    for hit in report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule_id"] == "files/no-bom")
    {
        let rule = registration(&rules, hit);
        assert_eq!(rule["default_severity"], "warning");
        let path = hit["location"]["path"].as_str().unwrap();
        paths.push(path);
        match path {
            "utf8.cs" => {
                assert_eq!(hit["severity"], "warning");
                assert_eq!(hit["fix"]["safety"], "unsafe");
                assert_eq!(
                    hit["fix"]["edits"],
                    serde_json::json!([{"span":{"start":0,"end":3},"replacement":""}])
                );
            }
            "utf16.cs" => {
                assert_eq!(hit["severity"], "error");
                assert!(hit["fix"].is_null());
            }
            _ => panic!("unexpected BOM: {path}"),
        }
    }
    paths.sort_unstable();
    assert_eq!(paths, ["utf16.cs", "utf8.cs"]);
}
