use super::*;
use lintpile_core::{Linter, RuleSeverityOverride};

const X: &str = "Content/X.uasset";
const Y: &str = "Content/Y.umap";
const PLUGIN: &str = "Plugins/Optional/Folder/Content/X.uasset";
const DESCRIPTOR: &str = "Plugins/Optional/Folder/P.uplugin";
const CONTENT: &[u8] = br#"{"FileVersion":3,"CanContainContent":true}"#;

fn asset(from: &str, to: &str) -> Vec<u8> {
    build_synthetic_ue5_uasset(from, &[from, to], &[(-1, 1)])
}

fn analyze(ctx: &WorkspaceContext) -> WorkspaceAnalysis {
    crate::UnrealLinter.analyze_workspace(ctx, &LintpileConfig::default())
}

#[test]
fn descriptor_not_folder_names_the_mount_in_both_file_orders() {
    let mut ctx = workspace([
        (X, asset("/Game/X", "/P/X")),
        (PLUGIN, asset("/P/X", "/Game/X")),
        (DESCRIPTOR, [b"\xef\xbb\xbf".as_slice(), CONTENT].concat()),
    ]);
    let hits = check_uasset_workspace(&ctx, &UnrealLinterConfig::default());
    let [hit] = hits.as_slice() else {
        panic!("expected cross-mount cycle")
    };
    assert_eq!(hit.rule_id, RULE_UASSET_CIRCULAR_REF);
    assert_eq!(hit.location.path, X);
    assert_eq!(
        hit.message,
        "Package header import cycle: /Game/X -> /P/X -> /Game/X"
    );
    for _ in 0..2 {
        ctx.files.reverse();
        let pass = crate::UnrealLinter;
        let cfg = LintpileConfig::default();
        let scan = pass.workspace_pass(&cfg).unwrap();
        scan.observe(Utf8Path::new(X), &asset("/Game/X", "/P/X"));
        let result = scan.finish(&ctx);
        assert_eq!(result.inventory, Inventory::Complete);
        assert_eq!(result.diagnostics, hits);
    }
    for target in ["/Folder/X", "/P/Other", "/Game/X"] {
        let ctx = workspace([
            (X, asset("/Game/X", target)),
            (PLUGIN, asset("/P/X", "/Game/X")),
            (DESCRIPTOR, CONTENT.to_vec()),
        ]);
        assert_eq!(analyze(&ctx).diagnostics, [] as [Diagnostic; 0]);
    }
}

#[test]
fn a_plugin_can_neither_create_nor_erase_project_edges_by_sharing_a_stem() {
    for (project_target, plugin_target) in [("/Game/Leaf", "/Game/Y"), ("/Game/Y", "/Game/Leaf")] {
        let project = [
            (X, asset("/Game/X", project_target)),
            (Y, asset("/Game/Y", "/Game/X")),
        ];
        let expected = analyze(&workspace(project.clone())).diagnostics;
        assert_eq!(expected.len(), usize::from(project_target == "/Game/Y"));
        let mut ctx = workspace(project.into_iter().chain([
            (PLUGIN, asset("/P/X", plugin_target)),
            (DESCRIPTOR, CONTENT.to_vec()),
        ]));
        for _ in 0..2 {
            ctx.files.reverse();
            let result = analyze(&ctx);
            assert_eq!(result.inventory, Inventory::Complete);
            assert_eq!(result.diagnostics, expected);
        }
    }
}

#[test]
fn unresolved_providers_leave_other_cycles_intact_and_mark_coverage() {
    let mut files = vec![
        (X, asset("/Game/X", "/Game/Y")),
        (Y, asset("/Game/Y", "/Game/X")),
    ];
    let expected = analyze(&workspace(files.clone())).diagnostics;
    files.push((PLUGIN, asset("/P/X", "/Game/Y")));
    for descriptors in [
        vec![],
        vec![(DESCRIPTOR, b"{".to_vec())],
        vec![(
            DESCRIPTOR,
            br#"{"FileVersion":3,"CanContainContent":false}"#.to_vec(),
        )],
        vec![(
            DESCRIPTOR,
            br#"{"FileVersion":3,"CanContainContent":true,"ExplicitlyLoaded":true}"#.to_vec(),
        )],
        vec![
            (DESCRIPTOR, CONTENT.to_vec()),
            ("Plugins/Other/P.uplugin", CONTENT.to_vec()),
        ],
        vec![
            (DESCRIPTOR, CONTENT.to_vec()),
            ("Plugins/Optional/Folder/Q.uplugin", CONTENT.to_vec()),
        ],
    ] {
        let result = analyze(&workspace(files.clone().into_iter().chain(descriptors)));
        assert_eq!(result.inventory, Inventory::Partial);
        assert_eq!(result.diagnostics, expected);
    }
    files.push((DESCRIPTOR, CONTENT.to_vec()));
    let ctx = workspace(files);
    let mut cfg = LintpileConfig::default();
    cfg.workspace.max_text_read_bytes = CONTENT.len() as u64;
    let run = |cfg: &LintpileConfig| crate::UnrealLinter.analyze_workspace(&ctx, cfg).inventory;
    assert_eq!(run(&cfg), Inventory::Complete);
    cfg.workspace.max_text_read_bytes -= 1;
    assert_eq!(run(&cfg), Inventory::Partial);
    cfg.rules
        .insert(RULE_UASSET_CIRCULAR_REF.into(), RuleSeverityOverride::Off);
    assert_eq!(run(&cfg), Inventory::Complete);
}

#[test]
fn same_mount_duplicates_have_no_winning_provider() {
    let mut ctx = workspace([
        (X, asset("/Game/X", "/Game/Y")),
        (Y, asset("/Game/Y", "/Game/X")),
        ("Content/X.UMAP", asset("/Game/X", "/Game/Other")),
    ]);
    for _ in 0..2 {
        ctx.files.reverse();
        let result = analyze(&ctx);
        assert_eq!(result.inventory, Inventory::Partial);
        assert_eq!(result.diagnostics, [] as [Diagnostic; 0]);
    }
}

#[test]
fn accepted_extensions_round_trip_without_folding_the_stem() {
    let project = |path: &str| rel_path_to_game_package(Utf8Path::new(path));
    assert_eq!(project(PLUGIN), None);
    assert_eq!(project("Engine/Content/X.umap"), None);
    assert_eq!(project("Content/X.uasset.bak"), None);
    for extension in ["umap", "uasset"] {
        for bits in 0..1 << extension.len() {
            let ext: String = extension
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    if bits & (1 << i) == 0 {
                        c
                    } else {
                        c.to_ascii_uppercase()
                    }
                })
                .collect();
            assert_eq!(
                project(&format!(r"Content\Maps\MiX.{ext}")),
                Some("/Game/Maps/MiX".into())
            );
        }
    }
    let ctx = workspace([
        ("Content/X.UaSsEt", asset("/Game/X", "/Game/Y")),
        ("Content/Y.UMAP", asset("/Game/Y", "/Game/X")),
    ]);
    let hits = analyze(&ctx).diagnostics;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.path, "Content/X.UaSsEt");
    assert_eq!(
        hits[0].message,
        "Package header import cycle: /Game/X -> /Game/Y -> /Game/X"
    );
}

#[test]
fn invalid_mixed_case_header_still_reports_but_unrelated_suffix_does_not() {
    let result = analyze(&workspace([
        ("Content/X.uMaP", vec![0; 32]),
        ("Content/X.umap.bak", vec![0; 32]),
    ]));
    assert_eq!(result.inventory, Inventory::Partial);
    let [hit] = result.diagnostics.as_slice() else {
        panic!("expected only the invalid map")
    };
    assert_eq!(hit.location.path, "Content/X.uMaP");
    assert_eq!(hit.rule_id, RULE_UASSET_INVALID_HEADER);
}
