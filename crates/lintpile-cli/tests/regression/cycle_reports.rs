use super::{fs, project, run, Value};

#[test]
fn cycle_reports_list_group_members_not_invented_paths() {
    use std::fmt::Write;

    // Consumer -> prerequisites. The fork has two cycles but no simple cycle through all three.
    for (edges, cyclic) in [
        ([("A", "C"), ("B", "A"), ("C", "B")], true),
        ([("C", "B"), ("A", "C"), ("B", "A")], true),
        ([("A", "B;C"), ("B", "A"), ("C", "A")], true),
        ([("A", "C"), ("B", "A"), ("C", "")], false),
    ] {
        let dir = project();
        let root = dir.path();
        let mut xml = String::from(r#"<BuildGraph><Agent Name="Build" Type="Win64">"#);
        for (name, deps) in edges {
            let references: Vec<_> = deps.split_terminator(';').collect();
            let manifest = serde_json::json!({"name": name, "references": references});
            fs::write(root.join(format!("{name}.asmdef")), manifest.to_string()).unwrap();
            write!(xml, r#"<Node Name="{name}" Requires="{deps}"/>"#).unwrap();
        }
        xml.push_str("</Agent></BuildGraph>");
        fs::write(root.join("Build.xml"), xml).unwrap();
        let report = run(
            root,
            &["check", "--no-cache", "--shadow", "--format", "json"],
            0,
        );
        let json: Value = serde_json::from_str(&report).unwrap();
        for (id, message) in [
            (
                "arch/no-circular-dependencies",
                "circular dependency cycle detected; group members: A, B, C",
            ),
            (
                "unreal/buildgraph-cycle",
                "BuildGraph dependency cycle; group members: A, B, C",
            ),
        ] {
            let messages: Vec<_> = json["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d["rule_id"] == id)
                .map(|d| d["message"].as_str().unwrap())
                .collect();
            if cyclic {
                assert_eq!(messages, [message], "{edges:?}");
            } else {
                assert!(messages.is_empty(), "{edges:?}: {messages:?}");
            }
        }
    }
}

#[test]
fn deep_flat_buildgraph_is_independent_of_declaration_order() {
    let dir = project();
    let root = dir.path();
    for reverse in [false, true] {
        for cyclic in [false, true] {
            let xml = chain(reverse, cyclic);
            fs::write(root.join("Build.xml"), xml).unwrap();
            let data = super::run_json(
                root,
                &[
                    "check",
                    "--no-cache",
                    "--no-telemetry",
                    "--shadow",
                    "--format",
                    "json",
                    "Build.xml",
                ],
                0,
            );
            let metrics = &data["metrics"];
            assert_eq!(metrics["files_scanned"], 1);
            for field in [
                "over_limit",
                "binary",
                "invalid_utf8",
                "symlink",
                "partial_inventories",
            ] {
                assert_eq!(metrics["source_coverage"][field], 0);
            }
            let hits: Vec<_> = data["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d["rule_id"] == "unreal/buildgraph-cycle")
                .collect();
            assert_eq!(hits.len(), usize::from(cyclic));
            if cyclic {
                assert_eq!(
                    hits[0]["message"],
                    "BuildGraph dependency cycle; group members: N32766, N32767"
                );
            }
        }
    }
}

fn chain(reverse: bool, cyclic: bool) -> String {
    use std::fmt::Write;
    let count = 32_768;
    let mut xml = String::from(r#"<BuildGraph><Agent Name="Build" Type="Win64">"#);
    for index in 0..count {
        let i = if reverse { count - 1 - index } else { index };
        let next = if i + 1 < count {
            format!("N{}", i + 1)
        } else if cyclic {
            format!("N{}", i - 1)
        } else {
            String::new()
        };
        write!(xml, r#"<Node Name="N{i}" Requires="{next}"/>"#).expect("write node");
    }
    xml.push_str("</Agent></BuildGraph>\n");
    xml
}
