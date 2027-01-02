use super::*;
use serde_json::{json, Value};

const SOURCE: &str = r#"void F(){
    // café
    LoadObject<T>(nullptr,TEXT("/Game/Arena.Arena"));
    StaticLoadObject(cls,nullptr,"/Game/Arena");
}"#;

fn file(path: &str, text: &str) -> FileContext {
    FileContext::from_bytes(path.into(), path.into(), text.as_bytes().to_vec())
}
fn cook() -> Value {
    let sample = include_str!("../../../../../docs/unreal-cook-selection.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    serde_json::from_str(sample).unwrap()
}
fn row(source: &str, targets: &[&str]) -> Value {
    json!({"package":source,"queries":{"all":targets,"hard":targets,"hard_game":targets,"hard_editor":[],"soft":[],"soft_game":[],"soft_editor":[]}})
}
fn editor() -> Value {
    let mut export: Value =
        serde_json::from_str(include_str!("../../../examples/registry.json")).unwrap();
    export["engine"] = json!("5.9.0");
    export["revision"] = json!("r7");
    export["sources"].as_array_mut().unwrap().extend([
        row("/Game/Arena", &["/Game/Map"]),
        row("/Game/Ramp_0", &["/Game/Arena", "/Game/Sky", "/Game/A+B"]),
        json!({"package":"/Game/Sky","queries":null}),
    ]);
    export
}
fn scope() -> Scope {
    Scope {
        engine: "5.9.0".into(),
        revision: "r7".into(),
        target: "Win64-Shipping".into(),
        invocation: "arena-list-v1".into(),
    }
}
fn run(source: &str, export: &Value, selection: &Value) -> Result<Review, String> {
    trace(
        &file("Arena.cpp", source),
        "/Game/Arena",
        scope(),
        &file("editor.json", &export.to_string()),
        &file("cook.json", &selection.to_string()),
    )
}

#[test]
fn joins_actual_selection_not_allowances_soft_edges_or_editor_only_imports() {
    let review = run(SOURCE, &editor(), &cook()).unwrap();
    assert_eq!(review.sites.len(), 2);
    let first = review.sites[0].span.unwrap();
    assert_eq!(
        &SOURCE[first.start..first.end],
        r#"LoadObject<T>(nullptr,TEXT("/Game/Arena.Arena"))"#
    );
    let rows = review.packages;
    assert_eq!(rows.len(), 5);
    assert!(!rows.contains_key("/Game/Ramp"));
    assert_eq!(rows["/Game/Arena"].parent, None);
    assert_eq!(rows["/Game/Arena"].selection, Selection::Listed);
    assert_eq!(rows["/Game/Map"].parent.as_deref(), Some("/Game/Arena"));
    assert_eq!(rows["/Game/Ramp_0"].parent.as_deref(), Some("/Game/Map"));
    assert_eq!(rows["/Game/Sky"].parent.as_deref(), Some("/Game/Ramp_0"));
    assert_eq!(rows["/Game/Sky"].selection, Selection::NotListed);
    assert!(!rows["/Game/Sky"].outgoing_known);
    assert_eq!(rows["/Game/A+B"].selection, Selection::Unrepresentable);
    assert!(!rows["/Game/A+B"].outgoing_known);
    let mut changed = cook();
    changed["actual"]["selected"][1] = json!("/Game/Sky");
    changed["instigators"][0]["to"] = json!("/Game/Sky");
    let mut decoy = changed.clone();
    decoy["actual"]["selected"][1] = json!("/Game/Day");
    decoy["instigators"][0]["to"] = json!("/Game/Day");
    assert_eq!(decoy.to_string().len(), changed.to_string().len());
    assert_eq!(
        run(SOURCE, &editor(), &decoy).unwrap().packages["/Game/Sky"].selection,
        Selection::NotListed
    );
    let mut export = editor();
    export["sources"][3] = row("/Game/Sky", &[]);
    let new = run(SOURCE, &export, &changed).unwrap();
    assert_eq!(new.packages["/Game/Sky"].selection, Selection::Listed);
    assert!(new.packages["/Game/Sky"].outgoing_known);
}

#[test]
fn parent_is_stable_across_equal_paths_and_ignores_back_edges() {
    let mut export = editor();
    let rows = export["sources"].as_array_mut().unwrap();
    rows[1] = row("/Game/Arena", &["/Game/Z", "/Game/Map"]);
    rows.push(row("/Game/Z", &["/Game/Ramp_0"]));
    for _ in 0..2 {
        let result = run(SOURCE, &export, &cook()).unwrap();
        assert_eq!(
            result.packages["/Game/Ramp_0"].parent.as_deref(),
            Some("/Game/Map")
        );
        export["sources"].as_array_mut().unwrap().reverse();
    }
}

#[test]
fn no_join_from_weak_or_mismatched_evidence() {
    for arg in [
        r#"TEXT("/Game/Arena" SUFFIX)"#,
        r#"TEXT("/Game/Arena", suffix)"#,
        r#""/Game/Arena.bad:sub""#,
        r#"Other("/Game/Arena")"#,
        r#"path, "/Game/Arena""#,
    ] {
        let cpp = format!("void F(){{LoadObject<T>(nullptr,{arg});}}");
        assert!(run(&cpp, &editor(), &cook()).is_err(), "{cpp}");
    }
    for field in ["engine", "revision", "target", "invocation"] {
        let mut report = cook();
        for side in ["planned", "observed"] {
            report[side][field] = json!("other");
        }
        assert!(run(SOURCE, &editor(), &report).is_err());
    }
    for field in ["selection_complete", "config_complete", "mounts_complete"] {
        let mut report = cook();
        report[field] = json!(false);
        assert!(run(SOURCE, &editor(), &report).is_err());
    }
    let mut report = cook();
    report["instigators"] = json!([]);
    assert!(run(SOURCE, &editor(), &report).is_err());
    report["mounts"] = json!(["/Tools"]);
    report["actual"] = json!({"roots":[],"selected":[]});
    report["instigators"] = json!([]);
    assert!(run(SOURCE, &editor(), &report).is_err());
    report["mounts"] = json!(["/Game"]);
    assert_eq!(
        run(SOURCE, &editor(), &report).unwrap().packages["/Game/Arena"].selection,
        Selection::NotListed
    );
    let mut export = editor();
    export["revision"] = json!("other");
    assert!(run(SOURCE, &export, &cook()).is_err());
    let mut export = editor();
    export["sources"][3]["package"] = json!("/Game/sky");
    assert!(run(SOURCE, &export, &cook()).is_err());
}

#[test]
fn separate_calls_from_roots_and_keep_unsupported_sites() {
    let other = r#"void G(){
        FindObject<T>(nullptr,"/Game/Map");
        LoadObject<T>(nullptr,"/Game/Arena");
        LoadObject<T>(nullptr,path);
        LoadObject<T>(nullptr,"/Plugin/P");
        Other::LoadObject<T>(nullptr,"/Game/NotALoader");
    }"#;
    let mut files = [file("B.cpp", other), file("Arena.cpp", SOURCE)];
    let sites = occurrences(&files).unwrap();
    assert_eq!(sites.roots().len(), 2);
    assert_eq!(sites.unresolved().len(), 2);
    for (site, arg) in sites.unresolved().iter().zip(["path", r#""/Plugin/P""#]) {
        let span = site.span.unwrap();
        assert_eq!(site.path, "B.cpp");
        assert_eq!(
            &other[span.start..span.end],
            format!("LoadObject<T>(nullptr,{arg})")
        );
    }
    files.reverse();
    assert_eq!(
        serde_json::to_value(&sites).unwrap(),
        serde_json::to_value(occurrences(&files).unwrap()).unwrap()
    );
    let registry = file("editor.json", &editor().to_string());
    let report = file("cook.json", &cook().to_string());
    let mut reviews = sites.reviews(scope(), &registry, &report).unwrap();
    for root in ["/Game/Arena", "/Game/Map"] {
        let batch = reviews.next().unwrap();
        let mut expected = trace(&files[1], root, scope(), &registry, &report).unwrap();
        if root == "/Game/Arena" {
            let mut all = run(SOURCE, &editor(), &cook()).unwrap().sites;
            all.append(&mut expected.sites);
            expected.sites = all;
        }
        assert_eq!(
            serde_json::to_value(batch).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
    assert!(reviews.next().is_none());
}

#[test]
fn batch_validates_even_when_no_root_matches() {
    let files = [file("A.cpp", "void F(){}"), file("A.cpp", SOURCE)];
    assert!(occurrences(&[]).is_err());
    assert!(occurrences(&files).is_err());
    assert!(occurrences(&[file("A.cpp", SOURCE), file("B.cpp", "void F(")]).is_err());
    let empty = occurrences(&files[..1]).unwrap();
    let report = file("cook.json", &cook().to_string());
    let registry = file("editor.json", &editor().to_string());
    assert_eq!(
        empty.reviews(scope(), &registry, &report).unwrap().count(),
        0
    );
    let mut wrong = scope();
    wrong.target = "other".into();
    assert!(empty.reviews(wrong, &registry, &report).is_err());
    let aliases = occurrences(&[
        file("A.cpp", SOURCE),
        file("B.cpp", &SOURCE.replace("Arena", "arena")),
    ])
    .unwrap();
    assert!(aliases.reviews(scope(), &registry, &report).is_err());
}

#[test]
fn direct_root_and_long_chain_have_independent_parents() {
    let mut export = editor();
    let mut rows = vec![row("/Game/Only", &[])];
    for i in 0..12 {
        rows.push(row(&format!("/Game/N{i}"), &[&format!("/Game/N{}", i + 1)]));
    }
    export["sources"] = Value::Array(rows);
    let sites = occurrences(&[file(
        "Both.cpp",
        r#"void F(){
        LoadObject<T>(nullptr,"/Game/Only");
        LoadObject<T>(nullptr,"/Game/N0");
    }"#,
    )])
    .unwrap();
    let registry = file("editor.json", &export.to_string());
    let report = file("cook.json", &cook().to_string());
    let mut reviews = sites.reviews(scope(), &registry, &report).unwrap();
    let chain = reviews.next().unwrap();
    assert_eq!(chain.packages.len(), 13);
    assert_eq!(
        chain.packages["/Game/N12"].parent.as_deref(),
        Some("/Game/N11")
    );
    assert!(!chain.packages["/Game/N12"].outgoing_known);
    let direct = reviews.next().unwrap();
    assert_eq!(direct.packages.len(), 1);
    assert_eq!(direct.packages["/Game/Only"].parent, None);
    assert!(direct.packages["/Game/Only"].outgoing_known);
}
