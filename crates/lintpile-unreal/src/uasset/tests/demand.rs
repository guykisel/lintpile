use super::*;
use crate::UnrealLinter;
use lintpile_core::{Linter, RuleSeverityOverride};
use lintpile_test_support::PrefixReads;

fn disabled() -> LintpileConfig {
    let mut cfg = LintpileConfig::default();
    cfg.linters.unreal.uasset_max_hard_imports = 0;
    cfg.linters.unreal.report_editor_imports = true;
    for rule in UnrealLinter
        .rules()
        .into_iter()
        .filter(|r| r.tags.iter().any(|tag| tag == "uasset"))
    {
        cfg.rules.insert(rule.id, RuleSeverityOverride::Off);
    }
    cfg
}

#[test]
fn no_consumer_skips_observation_and_fallback_but_not_explicit_graph_queries() {
    let path = "Content/Broken.uasset";
    let mut ctx = workspace([(path, vec![0; 512])]);
    let reads = PrefixReads::record(&mut ctx);
    let mut cfg = disabled();
    for id in [
        None,
        Some(RULE_UASSET_OBJECT_REDIRECTOR),
        Some(RULE_UASSET_EDITOR_ONLY_REF),
    ] {
        if let Some(id) = id {
            cfg.linters.unreal.forbid_object_redirectors = false;
            cfg.linters.unreal.report_editor_imports = false;
            cfg.rules.remove(id);
        }
        let result = UnrealLinter.analyze_workspace(&ctx, &cfg);
        assert_eq!(reads.count(path), 0);
        assert_eq!(result.inventory, Inventory::Complete);
        assert_eq!(result.diagnostics, Vec::new());
        assert!(UnrealLinter.workspace_pass(&cfg).is_none());
    }
    let _graph = package_import_graph(&ctx, &cfg);
    assert_eq!(reads.count(path), 1);
}

#[test]
fn each_consumer_alone_requires_package_evidence() {
    let a = "Content/A.uasset";
    let b = "Content/B.umap";
    let broken = "Content/Broken.uasset";
    let mut ctx = workspace([
        (
            a,
            build_synthetic_ue5_uasset(
                "/Game/A",
                &["/Game/A", "/Game/B", "/Script/UnrealEd", "ObjectRedirector"],
                &[(3, 1), (-1, 2)],
            ),
        ),
        (
            b,
            build_synthetic_ue5_uasset("/Game/B", &["/Game/B", "/Game/A"], &[(-1, 1)]),
        ),
        (broken, vec![0; 512]),
    ]);
    let reads = PrefixReads::record(&mut ctx);
    for (index, (id, paths)) in [
        (RULE_UASSET_INVALID_HEADER, &[broken][..]),
        (RULE_UASSET_CIRCULAR_REF, &[a]),
        (RULE_UASSET_EXCESSIVE_HARD_REFS, &[a, b]),
        (RULE_UASSET_OBJECT_REDIRECTOR, &[a]),
        (RULE_UASSET_EDITOR_ONLY_REF, &[a]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut cfg = disabled();
        cfg.rules.insert(id.into(), RuleSeverityOverride::Hint);
        let result = UnrealLinter.analyze_workspace(&ctx, &cfg);
        for path in [a, b, broken] {
            assert_eq!(reads.count(path), index + 1, "{id}");
        }
        assert_eq!(
            result.inventory == Inventory::Complete,
            id == RULE_UASSET_INVALID_HEADER,
            "{id}"
        );
        assert!(result.diagnostics.iter().all(|d| d.rule_id == id));
        assert_eq!(
            result
                .diagnostics
                .iter()
                .map(|d| d.location.path.as_str())
                .collect::<Vec<_>>(),
            paths,
            "{id}"
        );
    }
}
