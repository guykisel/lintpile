use super::*;

#[test]
fn expand_before_parsing_and_use_the_value_at_each_declaration() {
    let xml = r#"<BuildGraph>
  <Property Name="Flag" Value="true Or true"/>
  <Property Name="Saved" Value="$(FLAG)"/>
  <Agent Name="A" Type="Win64">
    <Node Name="Live" If="!$(Flag)"/>
    <Node Name="Off" If="!($(Flag))"/>
  </Agent>
  <Property Name="Flag" Value="false"/>
  <Agent Name="B" Type="Win64">
    <Node Name="Live" If="$(Flag)"/>
    <Node Name="Ship" Requires="Live;Off" If="$(Saved)"/>
  </Agent>
</BuildGraph>"#;
    let findings = check(xml);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule_id, RULE_BG_UNDEFINED_REF);
    assert!(findings[0].message.contains("Off"));
}

#[test]
fn disabled_subtrees_exclude_inner_tags_and_cycles() {
    let xml = r##"<BuildGraph><Property Name="Flavor" Value=""/>
<Agent Name="A" Type="Win64">
  <Node Name="Pack"><Do If="Flavor == ''"><Copy Tag="#Off"/></Do>
    <Copy Tag="#Live" If="'$(Flavor)' == ''"/></Node>
  <Do If="&quot;false&quot;"><Node Name="Loop" Requires="Loop"/></Do>
  <Node Name="Ship" Requires="#Live;#Off"/>
</Agent></BuildGraph>"##;
    let findings = check(xml);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule_id, RULE_BG_UNDEFINED_REF);
    assert!(findings[0].message.contains("#Off"));
}

#[test]
fn possible_writes_prevent_stale_property_decisions() {
    for change in [
        r#"<Property Name="Flag" Value="true" If="$(Override)"/>"#,
        r#"<Property Name="Flag" Value="$(Unknown)"/>"#,
        r#"<Property Name="Flag">true</Property>"#,
        r#"<Do If="$(Maybe)"><Property Name="Flag" Value="true"/></Do>"#,
        r#"<Include Script="Other.xml"/>"#,
        r#"<Expand Name="Override"/>"#,
    ] {
        let xml = format!(
            r#"<BuildGraph><Property Name="Flag" Value="false"/>{change}
<Agent Name="A" Type="Win64"><Node Name="Pack" If="$(Flag)"/>
<Node Name="Ship" Requires="Pack"/></Agent></BuildGraph>"#
        );
        assert!(check(&xml).is_empty(), "{change}");
    }
}

#[test]
fn disabled_writes_do_not_invalidate_existing_bindings() {
    let xml = r#"<BuildGraph>
    <Property Name="Build" Value="false"/>
    <Do If="$(Build)"><Property Name="Build" Value="true"/></Do>
    <Agent Name="A" Type="Win64">
        <Node Name="Build" If="$(Build)"/>
        <Node Name="Use" Requires="Build"/>
    </Agent></BuildGraph>"#;
    let findings = check(xml);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule_id, RULE_BG_UNDEFINED_REF);
}
