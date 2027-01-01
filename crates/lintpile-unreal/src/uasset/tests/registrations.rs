use super::*;
use lintpile_core::{config::PackageRegistrations, Linter, RuleSeverityOverride};
use serde_json::{json, Value};

const FILE: &str = "Evidence/packages.json";
const P: &str = "Plugins/First/Content/X.uasset";
const Q: &str = "Plugins/Second/Content/X.uasset";
const EXPLICIT: &[u8] = br#"{"FileVersion":3,"CanContainContent":true,"ExplicitlyLoaded":true}"#;

fn config() -> LintpileConfig {
    let mut cfg = LintpileConfig::default();
    cfg.linters.unreal.package_registrations = Some(PackageRegistrations {
        path: FILE.into(),
        engine: "5.9-cl1".into(),
        revision: "abc".into(),
    });
    cfg
}

fn export(first: bool) -> Value {
    let (x, y, mount) = if first {
        (P, "Plugins/First/Content/Y.umap", "P")
    } else {
        (Q, "Plugins/Second/Content/Y.umap", "Q")
    };
    json!({"version":1,"engine":"5.9-cl1","revision":"abc","bindings":[
        {"path":x,"package":format!("/{mount}/X")},
        {"path":y,"package":format!("/{mount}/Y")}]})
}

fn files(snapshot: &Value) -> Vec<(&'static str, Vec<u8>)> {
    let asset = |from, to| build_synthetic_ue5_uasset(from, &[to], &[(-1, 0)]);
    vec![
        (P, asset("/P/X", "/P/Y")),
        ("Plugins/First/Content/Y.umap", asset("/P/Y", "/P/X")),
        ("Plugins/First/P.uplugin", EXPLICIT.to_vec()),
        (Q, asset("/Q/X", "/Q/Y")),
        ("Plugins/Second/Content/Y.umap", asset("/Q/Y", "/Q/X")),
        ("Plugins/Second/Q.uplugin", EXPLICIT.to_vec()),
        (FILE, snapshot.to_string().into_bytes()),
    ]
}

#[test]
fn only_registered_sources_participate_in_cycles_and_both_traversals() {
    for (first, location, mount, other) in [(true, P, "P", "Q"), (false, Q, "Q", "P")] {
        let mut ctx = workspace(files(&export(first)));
        ctx.files.reverse();
        let result = crate::UnrealLinter.analyze_workspace(&ctx, &config());
        assert_eq!(result.inventory, Inventory::Partial);
        let [hit] = result.diagnostics.as_slice() else {
            panic!("expected one registered cycle")
        };
        let x = format!("/{mount}/X");
        let y = format!("/{mount}/Y");
        assert_eq!(hit.rule_id, RULE_UASSET_CIRCULAR_REF);
        assert_eq!(hit.location.path, location);
        assert_eq!(
            hit.message,
            format!("Package header import cycle: {x} -> {y} -> {x}")
        );
        let graph = package_import_graph(&ctx, &config());
        for (paths, target) in [
            (graph.paths_from(&x, &(), |_| true), &y),
            (graph.paths_to(&y, &(), |_| true), &x),
        ] {
            assert_eq!(paths.inventory(), Inventory::Partial);
            let Coverage::Covered(walk) = paths.witness(target) else {
                panic!("missing edge")
            };
            assert_eq!(walk.first.from, x);
            assert_eq!(walk.first.to, y);
            assert_eq!(walk.first.site.path, location);
            assert!(matches!(
                paths.witness(&format!("/{other}/X")),
                Coverage::Unknown
            ));
        }
    }
}

#[test]
fn bindings_never_supply_imports_and_default_stays_offline() {
    let mut inputs = files(&export(true));
    inputs.drain(3..6);
    let ctx = workspace(inputs.clone());
    let offline = crate::UnrealLinter.analyze_workspace(&ctx, &LintpileConfig::default());
    assert_eq!(offline.inventory, Inventory::Partial);
    assert_eq!(offline.diagnostics, [] as [Diagnostic; 0]);
    let registered = crate::UnrealLinter.analyze_workspace(&ctx, &config());
    assert_eq!(registered.inventory, Inventory::Complete);
    assert_eq!(registered.diagnostics.len(), 1);
    inputs[1].1 = build_synthetic_ue5_uasset("/P/Y", &[], &[]);
    let ctx = workspace(inputs);
    let result = crate::UnrealLinter.analyze_workspace(&ctx, &config());
    assert_eq!(result.inventory, Inventory::Complete);
    assert_eq!(result.diagnostics, [] as [Diagnostic; 0]);
    let graph = package_import_graph(&ctx, &config());
    let x = "/P/X".to_owned();
    let y = "/P/Y".to_owned();
    assert!(matches!(
        graph.paths_to(&x, &(), |_| true).witness(&y),
        Coverage::Missing(())
    ));
    assert!(matches!(
        graph.paths_from(&x, &(), |_| true).witness(&y),
        Coverage::Covered(_)
    ));
}

#[test]
fn reject_stale_ambiguous_or_unselected_evidence_atomically() {
    let reject = |inputs, cfg: &LintpileConfig| {
        let result = crate::UnrealLinter.analyze_workspace(&workspace(inputs), cfg);
        assert_eq!(result.inventory, Inventory::Partial);
        assert_eq!(result.diagnostics, [] as [Diagnostic; 0]);
        assert!(serde_json::to_string(&result.input_gaps)
            .unwrap()
            .contains("package-registrations/v1"));
    };
    for (field, value) in [
        ("engine", json!("5.9-cl2")),
        ("revision", json!("def")),
        ("version", json!(2)),
        ("other", json!(true)),
    ] {
        let mut bad = export(true);
        bad[field] = value;
        reject(files(&bad), &config());
    }
    for (path, package) in [
        (P, "/P/X"),
        (Q, "/P/X"),
        (Q, "/Q/x"),
        ("Plugins/Missing/Content/X.uasset", "/Missing/X"),
        ("Plugins/Second/Content/./X.uasset", "/Q/X"),
        ("../X.uasset", "/Q/X"),
    ] {
        let mut bad = export(true);
        bad["bindings"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path":path,"package":package}));
        reject(files(&bad), &config());
    }
    let mut duplicate = files(&export(true));
    duplicate.push((
        "Plugins/First/Content/X.umap",
        build_synthetic_ue5_uasset("/P/X", &[], &[]),
    ));
    reject(duplicate, &config());
    let mut absent = files(&export(true));
    absent.pop();
    reject(absent.clone(), &config());
    let mut cfg = config();
    cfg.workspace.max_text_read_bytes = 100;
    reject(files(&export(true)), &cfg);
    cfg.rules
        .insert(RULE_UASSET_CIRCULAR_REF.into(), RuleSeverityOverride::Off);
    assert_eq!(
        crate::UnrealLinter
            .analyze_workspace(&workspace(absent), &cfg)
            .inventory,
        Inventory::Complete
    );
}
