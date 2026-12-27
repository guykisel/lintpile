//! Workspace ratios need a complete inventory, unlike individual edges.
use super::*;
use lintpile_core::DependencyBoundary;
use lintpile_test_support::workspace;

#[test]
fn partial_graph_preserves_cycles_but_not_graph_wide_ratios() {
    let ws = workspace([
        ("A.asmdef", br#"{"name":"A","references":["B"]}"#.to_vec()),
        ("B.asmdef", br#"{"name":"B","references":["A"]}"#.to_vec()),
        ("C.asmdef", br#"{"name":"C"}"#.to_vec()),
        ("D.asmdef", br#"{"name":"D"}"#.to_vec()),
        ("Assets/Tools~/E.asmdef", vec![b' '; 65]),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.max_nccd = Some(0.0);
    cfg.workspace.max_text_read_bytes = 64;
    let ids = |cfg: &LintpileConfig| {
        ArchLinter
            .check_workspace(&ws, cfg)
            .into_iter()
            .map(|d| d.rule_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&cfg), [RULE_NO_CIRCULAR_DEPENDENCIES]);
    cfg.targets.insert("unity".into(), "2022.3.1f1".into());
    assert_eq!(
        ids(&cfg),
        [RULE_NO_CIRCULAR_DEPENDENCIES, RULE_HIGH_COUPLING_NCCD]
    );
    assert!(!ArchLinter.expects_source(&ws.files[4].rel_path, &cfg));
}

#[test]
fn recovered_build_script_keeps_literal_edges_without_restoring_ratios() {
    let ws = workspace([
        (
            "Game.Build.cs",
            b"PublicDependencyModuleNames.Add(\"Editor\"); class Broken {".to_vec(),
        ),
        ("Editor.Build.cs", b"class Editor {}".to_vec()),
        ("A.Build.cs", b"class A {}".to_vec()),
        ("B.Build.cs", b"class B {}".to_vec()),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.max_nccd = Some(0.0);
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "Game".into(),
        forbid: vec!["Editor".into()],
        reason: None,
        hint: None,
    });
    let hits = ArchLinter.check_workspace(&ws, &cfg);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rule_id, RULE_FORBIDDEN_DEPENDENCY);
    assert_eq!(hits[0].location.path, "Game.Build.cs");
}

#[test]
fn failed_manifest_reads_and_parses_withhold_both_ratios() {
    // Three callers make Core stable; four outgoing edges make Hot volatile.
    let files = [
        (
            "A.asmdef",
            br#"{"name":"A","references":["Core"]}"#.to_vec(),
        ),
        (
            "B.asmdef",
            br#"{"name":"B","references":["Core"]}"#.to_vec(),
        ),
        (
            "C.asmdef",
            br#"{"name":"C","references":["Core"]}"#.to_vec(),
        ),
        (
            "Core.asmdef",
            br#"{"name":"Core","references":["Hot"]}"#.to_vec(),
        ),
        (
            "Hot.asmdef",
            br#"{"name":"Hot","references":["A","B","C","D"]}"#.to_vec(),
        ),
        ("D.asmdef", br#"{"name":"D"}"#.to_vec()),
    ];
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.max_nccd = Some(0.0);
    cfg.linters.arch.check_stable_dependencies = true;
    let check = |extra: Option<(&str, Vec<u8>)>| {
        let ws = workspace(files.clone().into_iter().chain(extra));
        ArchLinter
            .check_workspace(&ws, &cfg)
            .into_iter()
            .map(|d| d.rule_id)
            .collect::<Vec<_>>()
    };
    let complete = [
        RULE_NO_CIRCULAR_DEPENDENCIES,
        RULE_UNSTABLE_DEPENDENCY,
        RULE_HIGH_COUPLING_NCCD,
    ];
    assert_eq!(check(None), complete);
    assert_eq!(
        check(Some(("Cargo.toml", b"[workspace]".to_vec()))),
        complete
    );
    assert_eq!(
        check(Some(("E.Build.cs", b"class E {}".to_vec()))),
        complete
    );
    for (path, bytes) in [
        ("E.asmdef", b"{".to_vec()),
        ("E.asmdef", vec![0]),
        ("E.asmdef", vec![0xff]),
        ("E.uplugin", b"{".to_vec()),
        ("E.Build.cs", b"class E {".to_vec()),
        ("Cargo.toml", b"[".to_vec()),
        ("Cargo.toml", vec![0]),
    ] {
        assert_eq!(
            check(Some((path, bytes))),
            [RULE_NO_CIRCULAR_DEPENDENCIES],
            "{path}"
        );
    }
}

#[test]
fn skipped_inner_workspace_cannot_resolve_an_outer_alias() {
    let deps = |inner: &str| {
        let ws = workspace([
            (
                "Cargo.toml",
                b"[workspace.dependencies]\nlib={package='Outer'}".to_vec(),
            ),
            ("game/Cargo.toml", inner.as_bytes().to_vec()),
            (
                "game/client/Cargo.toml",
                b"[package]\nname='client'\n[dependencies]\nlib.workspace=true".to_vec(),
            ),
        ]);
        let mut cfg = LintpileConfig::default();
        cfg.workspace.max_text_read_bytes = 64;
        let inventory = load_workspace_module_deps(&ws, &cfg);
        inventory.domains[&Domain::Cargo]["client"].deps.clone()
    };
    let inner = "[workspace.dependencies]\nlib={package='Inner'}";
    assert!(deps(inner).contains("Inner"));
    assert!(deps(&format!("{inner:>65}")).is_empty());
    assert!(deps("[workspace!").is_empty());
    assert!(deps("[package]\nname='game'").contains("Outer"));
}
