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
