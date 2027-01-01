use super::check;

#[test]
fn locals_end_at_their_node_or_agent_but_updates_reach_the_owner() {
    let xml = r##"<BuildGraph><Property Name="Global" Value="true"/>
<Agent Name="A" Type="Win64">
  <Property Name="Local" Value="true"/>
  <Node Name="Build">
    <Property Name="Task" Value="false"/>
    <Copy Tag="#Skipped" If="$(Task)"/>
    <Property Name="local" Value="$(Task)"/>
    <Property Name="Global" Value="$(Local)"/>
  </Node>
  <Node Name="Skipped" If="$(Local)"/>
  <Node Name="Next" If="$(Task)"/>
</Agent>
<Agent Name="B" Type="Win64" If="$(Local)">
  <Node Name="Outside"/>
  <Node Name="Disabled" If="$(Global)"/>
</Agent>
<Aggregate Name="All" Requires="Skipped;Disabled;Next;Outside;#Skipped"/>
</BuildGraph>"##;
    let findings = check(xml);
    assert_eq!(findings.len(), 3, "{findings:?}");
    for missing in ["Skipped", "Disabled", "#Skipped"] {
        assert!(
            findings
                .iter()
                .any(|d| d.rule_id == "unreal/buildgraph-undefined-ref"
                    && d.message.contains(&format!("`{missing}`"))),
            "{findings:?}"
        );
    }
}

#[test]
fn only_definitely_selected_blocks_bind_values() {
    for (guard, count) in [("true", 1), ("false", 0), ("$(Maybe)", 0)] {
        let xml = format!(
            r#"<BuildGraph><Property Name="Run" Value="true"/>
<Switch><Case If="{guard}"><Do If="true"><Property Name="Run" Value="false"/></Do></Case>
<Default><Property Name="Run" Value="true"/></Default></Switch>
<Agent Name="A" Type="Win64"><Node Name="Pack" If="$(Run)"/>
<Node Name="Ship" Requires="Pack"/></Agent></BuildGraph>"#
        );
        assert_eq!(check(&xml).len(), count, "{xml}");
    }
}

#[test]
fn a_possible_or_deferred_body_cannot_set_a_definite_value() {
    for (open, close) in [
        (r#"<Agent Name="A" Type="Win64" If="$(Maybe)">"#, "</Agent>"),
        (r#"<Do If="$(Maybe)">"#, "</Do>"),
        (r#"<Macro Name="Unused">"#, "</Macro>"),
        (r#"<ForEach Name="X" Values="$(List)">"#, "</ForEach>"),
    ] {
        let xml = format!(
            r#"<BuildGraph><Property Name="Run" Value="true"/>
{open}<Property Name="Run" Value="false"/>{close}
<Aggregate Name="All" Requires="Missing" If="$(Run)"/></BuildGraph>"#
        );
        assert_eq!(check(&xml).len(), 1, "{xml}");
    }
}

#[test]
fn explicit_parent_creation_extends_visibility_by_one_scope_only() {
    for (flag, count) in [(" True ", 1), ("false", 0), ("$(Unknown)", 0)] {
        let xml = format!(
            r#"<BuildGraph>
<Agent Name="A" Type="Win64">
  <Node Name="Set"><Property Name="Gate" Value="false" CreateInParentScope="{flag}"/></Node>
  <Node Name="Inside" If="$(Gate)"/>
</Agent>
<Agent Name="B" Type="Win64"><Node Name="Outside" If="$(Gate)"/></Agent>
<Aggregate Name="Both" Requires="Inside;Outside"/></BuildGraph>"#
        );
        let findings = check(&xml);
        assert_eq!(findings.len(), count, "{xml}");
        if let Some(d) = findings.first() {
            assert!(d.message.contains("`Inside`"));
        }
    }
}

#[test]
fn a_known_owner_survives_an_unknown_value() {
    let findings = check(
        r#"<BuildGraph><Property Name="Run" Value="$(Input)"/>
<Agent Name="A" Type="Win64"><Property Name="Run" Value="false"/></Agent>
<Aggregate Name="All" Requires="Missing" If="$(Run)"/></BuildGraph>"#,
    );
    assert!(findings.is_empty(), "{findings:?}");
}
