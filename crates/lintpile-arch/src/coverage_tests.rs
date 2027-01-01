//! Workspace ratios need a complete inventory, unlike individual edges.
use super::*;
use lintpile_core::{DependencyBoundary, Inventory};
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
    let analysis = ArchLinter.analyze_workspace(&ws, &cfg);
    assert_eq!(analysis.inventory, Inventory::Partial);
    let hits = analysis.diagnostics;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rule_id, RULE_FORBIDDEN_DEPENDENCY);
    assert_eq!(hits[0].location.path, "Game.Build.cs");
}

#[test]
fn only_active_consumers_require_an_inventory() {
    let ws = workspace([("Game.asmdef", b"{".to_vec())]);
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.max_nccd = None;
    cfg.linters.arch.check_circular_dependencies = false;
    let status = |cfg: &LintpileConfig| ArchLinter.analyze_workspace(&ws, cfg).inventory;
    assert_eq!(status(&cfg), Inventory::Complete);
    cfg.linters.arch.check_stable_dependencies = true;
    assert_eq!(status(&cfg), Inventory::Partial);
    cfg.rules.insert(
        RULE_UNSTABLE_DEPENDENCY.into(),
        lintpile_core::RuleSeverityOverride::Off,
    );
    assert_eq!(status(&cfg), Inventory::Complete);
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "*".into(),
        forbid: vec!["Editor".into()],
        reason: None,
        hint: None,
    });
    assert_eq!(status(&cfg), Inventory::Partial);
    cfg.linters.arch.enabled = false;
    assert_eq!(status(&cfg), Inventory::Complete);
}

fn coupled_assemblies() -> [(&'static str, Vec<u8>); 6] {
    // Three callers make Core stable; four outgoing edges make Hot volatile.
    [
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
    ]
}

#[test]
fn workspace_dispatch_only_runs_enabled_dependency_checks() {
    let ws = workspace(coupled_assemblies());
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "Core".into(),
        forbid: vec!["Hot".into()],
        reason: None,
        hint: None,
    });
    cfg.linters.arch.max_nccd = Some(0.0);
    cfg.linters.arch.check_stable_dependencies = true;
    let rules = [
        RULE_FORBIDDEN_DEPENDENCY,
        RULE_NO_CIRCULAR_DEPENDENCIES,
        RULE_UNSTABLE_DEPENDENCY,
        RULE_HIGH_COUPLING_NCCD,
    ];
    for id in rules {
        cfg.rules
            .insert(id.into(), lintpile_core::RuleSeverityOverride::Off);
    }
    let path = &ws.files[0].rel_path;
    assert!(!ArchLinter.needs_workspace_manifest(path, &cfg));
    for id in rules {
        let mut active = cfg.clone();
        active.rules.remove(id);
        assert!(ArchLinter.needs_workspace_manifest(path, &active));
        let result = ArchLinter.analyze_workspace(&ws, &active);
        assert_eq!(result.inventory, Inventory::Complete);
        let ids: Vec<_> = result
            .diagnostics
            .iter()
            .map(|d| d.rule_id.as_str())
            .collect();
        assert_eq!(ids, [id]);
    }
}

#[test]
fn incomplete_or_ambiguous_graphs_withhold_both_ratios() {
    let files = coupled_assemblies();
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
        ("other/D.asmdef", br#"{"name":"D"}"#.to_vec()),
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
        let inventory = DependencyChecks::active(&cfg).unwrap().load(&ws);
        inventory.domains[&Domain::Cargo].by_name["client"]
            [camino::Utf8Path::new("game/client/Cargo.toml")]
        .deps
        .clone()
    };
    let inner = "[workspace.dependencies]\nlib={package='Inner'}";
    assert!(deps(inner).contains("Inner"));
    assert!(deps(&format!("{inner:>65}")).is_empty());
    assert!(deps("[workspace!").is_empty());
    assert!(deps("[package]\nname='game'").contains("Outer"));
}

#[test]
fn ambiguous_assembly_names_preserve_declarations_not_invented_cycles() {
    // Neither game has a cycle. Joining their Clients would close Client -> UI -> Client.
    let files = [
        (
            "Game/Client.asmdef",
            br#"{"name":"Client","references":["UI"]}"#.to_vec(),
        ),
        ("Tools/Client.asmdef", br#"{"name":"Client"}"#.to_vec()),
        (
            "Tools/UI.asmdef",
            br#"{"name":"UI","references":["Client"]}"#.to_vec(),
        ),
        (
            "Standalone.asmdef",
            br#"{"name":"Client","references":["UI"]}"#.to_vec(),
        ),
        ("A.asmdef", br#"{"name":"A","references":["B"]}"#.to_vec()),
        ("B.asmdef", br#"{"name":"B","references":["A"]}"#.to_vec()),
    ];
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.max_nccd = Some(0.0);
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "*".into(),
        forbid: vec!["UI".into(), "Client".into()],
        reason: None,
        hint: None,
    });
    let mut reversed = files.clone();
    reversed.reverse();
    for order in [files, reversed] {
        let ws = workspace(order);
        let hits = ArchLinter.check_workspace(&ws, &cfg);
        let mut paths: Vec<_> = hits
            .iter()
            .filter(|d| d.rule_id == RULE_FORBIDDEN_DEPENDENCY)
            .map(|d| {
                (
                    d.location.path.as_str(),
                    d.related
                        .iter()
                        .map(|r| r.location.path.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        paths.sort();
        assert_eq!(
            paths,
            [
                ("Game/Client.asmdef", vec!["Tools/UI.asmdef"]),
                ("Standalone.asmdef", vec!["Tools/UI.asmdef"]),
                ("Tools/UI.asmdef", vec![])
            ]
        );
        assert_eq!(hits.len(), 4);
        let cycle = hits
            .iter()
            .find(|d| d.rule_id == RULE_NO_CIRCULAR_DEPENDENCIES)
            .unwrap();
        assert_eq!(cycle.location.path, "A.asmdef");
        assert_eq!(cycle.related[0].location.path, "B.asmdef");
    }
}

#[test]
fn cargo_namesakes_keep_declaring_paths_and_only_evidenced_targets() {
    let ws = workspace([
        (
            "Cargo.toml",
            b"[workspace.dependencies]\nfirst={package='Runtime',path='./a'}".to_vec(),
        ),
        (
            "one/Cargo.toml",
            b"[package]\nname='Game'\n[dependencies]\nfirst.workspace=true".to_vec(),
        ),
        (
            "two/Cargo.toml",
            b"[package]\nname='Game'\n[dependencies]\nRuntime={path='../z'}".to_vec(),
        ),
        (
            "other/Cargo.toml",
            b"[package]\nname='Game'\n[dependencies]\nRuntime='1'".to_vec(),
        ),
        ("a/Cargo.toml", b"[package]\nname='Runtime'".to_vec()),
        ("z/Cargo.toml", b"[package]\nname='Runtime'".to_vec()),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "Game".into(),
        forbid: vec!["Runtime".into()],
        reason: None,
        hint: None,
    });
    let hits = ArchLinter.check_workspace(&ws, &cfg);
    assert_eq!(hits.len(), 3);
    for (source, targets) in [
        ("one/Cargo.toml", vec!["a/Cargo.toml", "Cargo.toml"]),
        ("two/Cargo.toml", vec!["z/Cargo.toml"]),
        ("other/Cargo.toml", vec![]),
    ] {
        let hit = hits.iter().find(|d| d.location.path == source).unwrap();
        assert_eq!(hit.rule_id, RULE_FORBIDDEN_DEPENDENCY);
        assert_eq!(
            hit.related
                .iter()
                .map(|r| r.location.path.as_str())
                .collect::<Vec<_>>(),
            targets
        );
    }
}

#[test]
fn cargo_cycles_follow_the_same_target_as_direct_policy() {
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "Runtime".into(),
        forbid: vec!["Client".into()],
        reason: None,
        hint: None,
    });
    for (path, target, cyclic) in [
        ("../A", Some("A/Cargo.toml"), false),
        ("../Z", Some("Z/Cargo.toml"), true),
        ("../missing", None, false),
        ("../../Z", None, false),
    ] {
        let ws=workspace([
            ("A/Cargo.toml",b"[package]\nname='Client'\nversion='0.2.0'".to_vec()),
            ("Z/Cargo.toml",b"[package]\nname='Client'\nversion='0.1.0'\n[dependencies]\nRuntime={path='../Runtime'}".to_vec()),
            ("Runtime/Cargo.toml",format!("[package]\nname='Runtime'\n[dependencies]\nClient={{path='{path}'}}").into_bytes()),
        ]);
        let hits = ArchLinter.check_workspace(&ws, &cfg);
        assert_eq!(hits.len(), 1 + usize::from(cyclic), "{path}");
        assert_eq!(hits[0].rule_id, RULE_FORBIDDEN_DEPENDENCY);
        assert_eq!(
            hits[0].related.first().map(|r| r.location.path.as_str()),
            target
        );
        if cyclic {
            assert_eq!(hits[1].rule_id, RULE_NO_CIRCULAR_DEPENDENCIES);
            assert_eq!(hits[1].location.path, "Z/Cargo.toml");
            assert_eq!(hits[1].related[0].location.path, "Runtime/Cargo.toml");
        }
    }
}

#[test]
fn explicit_missing_path_does_not_select_a_unique_namesake() {
    let ws = workspace([
        (
            "Cargo.toml",
            b"[package]\nname='Client'\n[dependencies]\nEditor={path='missing'}".to_vec(),
        ),
        (
            "tools/Cargo.toml",
            b"[package]\nname='Editor'\n[dependencies]\nClient={path='..'}".to_vec(),
        ),
    ]);
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "Client".into(),
        forbid: vec!["Editor".into()],
        reason: None,
        hint: None,
    });
    let hits = ArchLinter.check_workspace(&ws, &cfg);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rule_id, RULE_FORBIDDEN_DEPENDENCY);
    assert_eq!(hits[0].related, Vec::new());
}

#[test]
fn disabled_architecture_does_not_request_graph_inputs() {
    let mut cfg = LintpileConfig::default();
    let path = camino::Utf8Path::new("A.asmdef");
    assert!(ArchLinter.needs_workspace_manifest(path, &cfg));
    cfg.linters.arch.enabled = false;
    assert!(!ArchLinter.needs_workspace_manifest(path, &cfg));
}

#[test]
fn every_graph_reader_requires_the_complete_manifest() {
    let mut cfg = LintpileConfig::default();
    for (path, text) in [
        ("Cargo.toml", "[package]\nname='A'"),
        ("A.uplugin", r#"{"Plugins":[]}"#),
        ("A.uplugin", "\u{feff}{\"Plugins\":[]}"),
        ("A.asmdef", r#"{"name":"A"}"#),
        ("A.asmdef", "\u{feff}{\"name\":\"A\"}"),
        ("A.Build.cs", "class A {}"),
    ] {
        let ws = workspace([(path, text.as_bytes().to_vec())]);
        cfg.workspace.max_text_read_bytes = text.len() as u64;
        assert!(
            DependencyChecks::active(&cfg)
                .unwrap()
                .load(&ws)
                .domains
                .values()
                .any(|group| group.by_name.contains_key("A")),
            "{path}"
        );
        assert_eq!(
            ArchLinter.analyze_workspace(&ws, &cfg).inventory,
            Inventory::Complete,
            "{path}"
        );
        cfg.workspace.max_text_read_bytes -= 1;
        assert_eq!(
            ArchLinter.analyze_workspace(&ws, &cfg).inventory,
            Inventory::Partial,
            "{path}"
        );
        assert!(
            DependencyChecks::active(&cfg)
                .unwrap()
                .load(&ws)
                .domains
                .is_empty(),
            "{path}"
        );
    }
}

#[test]
fn build_trials_and_imports_request_text_independently() {
    let path = Utf8PathBuf::from("menu.lintpile-build-trial.json");
    let ctx = FileContext::from_bytes(path.clone(), path.clone(), b"EditorOnly\n".to_vec());
    let mut cfg = LintpileConfig::default();
    cfg.linters
        .arch
        .forbidden_imports
        .push(lintpile_core::ForbiddenImportRule {
            mode: ImportMode::Literal,
            name: None,
            files: vec!["*.json".into()],
            exclude: vec!["skip.json".into()],
            patterns: vec!["EditorOnly".into()],
            message: "Editor asset".into(),
            hint: None,
        });
    for (off, expected) in [
        (vec![], vec![build_trial::INVALID, RULE_FORBIDDEN_IMPORT]),
        (vec![RULE_FORBIDDEN_IMPORT], vec![build_trial::INVALID]),
        (
            vec![build_trial::INVALID, build_trial::STALE],
            vec![RULE_FORBIDDEN_IMPORT],
        ),
        (
            vec![
                RULE_FORBIDDEN_IMPORT,
                build_trial::INVALID,
                build_trial::STALE,
            ],
            vec![],
        ),
    ] {
        cfg.rules.clear();
        for id in off {
            cfg.rules
                .insert(id.into(), lintpile_core::RuleSeverityOverride::Off);
        }
        assert_eq!(ArchLinter.expects_source(&path, &cfg), !expected.is_empty());
        let hits = ArchLinter.check_file(&ctx, &cfg);
        assert_eq!(
            hits.iter().map(|d| d.rule_id.as_str()).collect::<Vec<_>>(),
            expected
        );
        assert!(!ArchLinter.expects_source(camino::Utf8Path::new("skip.json"), &cfg));
    }
    for id in [build_trial::INVALID, build_trial::STALE] {
        cfg.rules.remove(id);
        assert!(ArchLinter.expects_source(&path, &cfg));
        cfg.rules
            .insert(id.into(), lintpile_core::RuleSeverityOverride::Off);
    }
    assert!(ArchLinter.expects_source(camino::Utf8Path::new("Cargo.toml"), &cfg));
    cfg.rules.clear();
    cfg.linters.arch.enabled = false;
    assert!(!ArchLinter.expects_source(&path, &cfg));
    assert_eq!(ArchLinter.check_file(&ctx, &cfg).len(), 0);
}

#[test]
fn missing_cargo_owner_keeps_proven_edges_without_guessing_aliases() {
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "game".into(),
        forbid: vec!["api".into(), "editor".into()],
        reason: None,
        hint: None,
    });
    for (alias, expected) in [
        ("", Inventory::Complete),
        ("api={workspace=true,optional=true}", Inventory::Complete),
        ("api.workspace=true", Inventory::Partial),
    ] {
        let member = format!(
            "[package]\nname='game'\nworkspace='..'\n[build-dependencies]\n{alias}\neditor='1'\n"
        );
        let ws = workspace([
            ("game/Cargo.toml", member.into_bytes()),
            ("api/Cargo.toml", b"[package]\nname='api'".to_vec()),
        ]);
        let analysis = ArchLinter.analyze_workspace(&ws, &cfg);
        assert_eq!(analysis.inventory, expected, "{alias}");
        assert_eq!(analysis.diagnostics.len(), 1);
        let hit = &analysis.diagnostics[0];
        assert_eq!(hit.rule_id, RULE_FORBIDDEN_DEPENDENCY);
        assert!(hit.message.contains("editor"));
    }
}

#[test]
fn cycle_ownership_follows_the_concrete_alias_not_the_package_name() {
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.check_circular_dependencies = true;
    cfg.linters.arch.boundaries.push(DependencyBoundary {
        from: "game".into(),
        forbid: vec!["codec".into()],
        reason: None,
        hint: None,
    });
    for (inherited, local, owns_cycle) in [("back", "leaf", true), ("leaf", "back", false)] {
        let ws = workspace([
            ("Cargo.toml", format!("[workspace.dependencies]\napi={{package='codec',path='{inherited}'}}").into_bytes()),
            ("game/Cargo.toml", format!("[package]\nname='game'\n[build-dependencies]\napi.workspace=true\nlocal={{package='codec',path='../{local}'}}").into_bytes()),
            ("back/Cargo.toml", b"[package]\nname='codec'\n[dependencies]\ngame={path='../game'}".to_vec()),
            ("leaf/Cargo.toml", b"[package]\nname='codec'".to_vec()),
        ]);
        let result = ArchLinter.analyze_workspace(&ws, &cfg);
        assert_eq!(result.inventory, Inventory::Partial);
        let hits = result.diagnostics;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].rule_id, RULE_FORBIDDEN_DEPENDENCY);
        assert_eq!(
            hits[0]
                .related
                .iter()
                .map(|r| r.location.path.as_str())
                .collect::<Vec<_>>(),
            ["back/Cargo.toml", "leaf/Cargo.toml", "Cargo.toml"]
        );
        let cycle = &hits[1];
        assert_eq!(cycle.rule_id, RULE_NO_CIRCULAR_DEPENDENCIES);
        assert_eq!(cycle.location.path, "back/Cargo.toml");
        assert_eq!(cycle.related[0].location.path, "game/Cargo.toml");
        assert_eq!(cycle.related.len(), 1 + usize::from(owns_cycle));
        if owns_cycle {
            assert_eq!(cycle.related[1].location.path, "Cargo.toml");
            assert_eq!(cycle.related[1].message, "workspace dependency");
        }
    }
}

#[test]
fn workspace_owner_is_listed_once_even_when_both_edges_are_inherited() {
    let game = "[package]\nname='game'\n[dependencies]\neditor.workspace=true\n";
    for (path, expected) in [
        ("game", vec!["game/Cargo.toml", "Cargo.toml"]),
        (".", vec!["Cargo.toml"]),
    ] {
        let mut files = vec![(
            "editor/Cargo.toml",
            b"[package]\nname='editor'\n[dependencies]\ngame.workspace=true".to_vec(),
        )];
        let mut root =
            format!("[workspace.dependencies]\neditor={{path='editor'}}\ngame={{path='{path}'}}\n");
        if path == "." {
            root.push_str(game);
        } else {
            files.push(("game/Cargo.toml", game.as_bytes().to_vec()));
        }
        files.push(("Cargo.toml", root.into_bytes()));
        let hits = ArchLinter.check_workspace(&workspace(files), &LintpileConfig::default());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, RULE_NO_CIRCULAR_DEPENDENCIES);
        let paths: Vec<_> = hits[0]
            .related
            .iter()
            .map(|r| r.location.path.as_str())
            .collect();
        assert_eq!(paths, expected);
    }
}

#[test]
fn external_inputs_need_an_intact_module_and_an_unambiguous_path() {
    let call = "ExternalDependencies.Add(ModuleDirectory);";
    let cfg = LintpileConfig::default();
    let check = |members: &str, body: &str| {
        let source = format!("class Game : ModuleRules {{ {members} public Game(ReadOnlyTargetRules t): base(t) {{\n{body}\n}} }}\nclass Helper {{ void Other(string ModuleDirectory) {{ }} }}");
        let ws = workspace([("Source/Game.Build.cs", source.as_bytes().to_vec())]);
        let hits = ArchLinter.check_workspace(&ws, &cfg);
        hits.into_iter()
            .map(|hit| {
                assert_eq!(hit.rule_id, external::RULE);
                let span = hit.location.span.unwrap();
                source[span.start..span.end].to_string()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        check("", call),
        ["ExternalDependencies.Add(ModuleDirectory)"]
    );
    for member in [
        "string ModuleDirectory;",
        "List<string> ExternalDependencies;",
        "string ModuleDirectory { get; set; }",
    ] {
        assert!(check(member, call).is_empty(), "{member}");
    }
    for prefix in [
        "var ExternalDependencies = new List<string>();",
        "var ModuleDirectory = filename;",
        "other.",
        "if (false)",
        "return;",
    ] {
        assert!(
            check("", &format!("{prefix} {call}")).is_empty(),
            "{prefix}"
        );
    }
    for body in [
        "#if false\nExternalDependencies.Add(ModuleDirectory);\n#endif",
        "var p = ModuleDirectory; p = filename; ExternalDependencies.Add(p);",
        "ExternalDependencies.Add(Resolve());",
        "ExternalDependencies.Add(Path.Combine(ModuleDirectory, name));",
        "ExternalDependencies.Add(ModuleDirectory;",
        "ExternalDependencies.Add(Path.Combine(ModuleDirectory, \"..\"));",
    ] {
        assert!(check("", body).is_empty(), "{body}");
    }
}

#[test]
fn disabling_directory_checks_preserves_independent_graph_demand() {
    let mut cfg = LintpileConfig::default();
    cfg.linters.arch.check_circular_dependencies = false;
    cfg.linters.arch.max_nccd = None;
    let path = camino::Utf8Path::new("Game.Build.cs");
    assert!(ArchLinter.expects_source(path, &cfg));
    assert!(!ArchLinter.expects_source(camino::Utf8Path::new("A.asmdef"), &cfg));
    cfg.rules.insert(
        external::RULE.into(),
        lintpile_core::RuleSeverityOverride::Off,
    );
    assert!(!ArchLinter.expects_source(path, &cfg));
    cfg.linters.arch.check_circular_dependencies = true;
    assert!(ArchLinter.expects_source(path, &cfg));
    let ws = workspace([(
        "Game.Build.cs",
        b"class Game : ModuleRules { Game() { ExternalDependencies.Add(ModuleDirectory); } }"
            .to_vec(),
    )]);
    assert_eq!(ArchLinter.check_workspace(&ws, &cfg), Vec::new());
}

#[test]
fn deep_module_chain_only_reports_the_final_component() {
    let modules: Vec<_> = (0..32_768)
        .map(|i| (format!("M{i}"), Utf8PathBuf::from(format!("M{i}.asmdef"))))
        .collect();
    let mut graph = ModuleGraph::new();
    let nodes: Vec<_> = modules
        .iter()
        .map(|(name, path)| graph.add_node((name, path)))
        .collect();
    for [from, to] in nodes.array_windows() {
        graph.add_edge(*from, *to, None);
    }
    let mut hits = Vec::new();
    check_dependency_cycles(&graph, &mut hits);
    assert_eq!(hits, [] as [Diagnostic; 0]);
    graph.add_edge(nodes[0], nodes[0], None);
    graph.add_edge(nodes[32767], nodes[32766], None);
    check_dependency_cycles(&graph, &mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.path, "M32766.asmdef");
    assert_eq!(hits[0].related.len(), 1);
    assert_eq!(hits[0].related[0].location.path, "M32767.asmdef");
}

#[test]
fn coupling_counts_each_dependency_once_per_root() {
    let mut graph = DiGraph::<(), ()>::new();
    let [a, b, c, d, _isolated] = [(); 5].map(|()| graph.add_node(()));
    // Diamond with a repeated edge, a cycle and a self-loop.
    graph.extend_with_edges([(a, b), (a, b), (a, c), (b, d), (c, d), (d, b), (d, d)]);
    assert_eq!(cumulative_dependencies(&graph), 4 + 2 + 3 + 2 + 1);
}

#[test]
fn lakos_nccd_and_martin_instability_compute_expected_metrics() {
    // Complete chain A -> B -> C -> D has high CCD = 4+3+2+1 = 10
    let mut graph = DiGraph::<String, ()>::new();
    let mod_a = graph.add_node("A".into());
    let mod_b = graph.add_node("B".into());
    let mod_c = graph.add_node("C".into());
    let mod_d = graph.add_node("D".into());
    graph.add_edge(mod_a, mod_b, ());
    graph.add_edge(mod_b, mod_c, ());
    graph.add_edge(mod_c, mod_d, ());

    let (ccd, nccd) = compute_lakos_nccd(&graph);
    assert_eq!(ccd, 10);
    assert!(nccd > 1.2);

    let inst = compute_martin_instability(&graph);
    assert!((inst[&mod_a] - 1.0).abs() < f64::EPSILON); // leaf caller: Ce=1, Ca=0 -> I=1.0
    assert!((inst[&mod_d] - 0.0).abs() < f64::EPSILON); // pure foundation: Ce=0, Ca=1 -> I=0.0
}
