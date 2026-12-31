use super::check;
use lintpile_core::{Confidence, Severity, Span};

#[test]
fn only_the_first_matching_arm_contributes_nodes_and_requirements() {
    const OTHER: &str = r#"<Node Name="Other"/>"#;
    const PRODUCER: &str = r#"<Node Name="Compile"/>"#;
    const BROKEN: &str = r#"<Node Name="Ship" Requires="Absent"/>"#;
    const CONSUMER: &str = r#"<Node Name="Cook" Requires="Compile"/>"#;
    for [a, b, fallback] in [
        [OTHER, PRODUCER, BROKEN],
        [OTHER, BROKEN, PRODUCER],
        [PRODUCER, OTHER, BROKEN],
        [PRODUCER, BROKEN, OTHER],
        [BROKEN, OTHER, PRODUCER],
        [BROKEN, PRODUCER, OTHER],
    ] {
        for (first, second, selected) in [
            (true, true, a),
            (true, false, a),
            (false, true, b),
            (false, false, fallback),
        ] {
            for newline in ["\n", "\r\n"] {
                let xml = format!(
                    r#"<BuildGraph xmlns="http://www.epicgames.com/BuildGraph">
<!-- Café -->
<Agent Name="A" Type="Win64"><Switch>
  <Case If="{first}">{a}</Case><Case If="{second}">{b}</Case>
  <Default>{fallback}</Default>
</Switch>{CONSUMER}</Agent></BuildGraph>"#
                )
                .replace('\n', newline);
                let mut expected = vec![];
                if selected == BROKEN {
                    expected.push((BROKEN, "Ship", "Absent"));
                }
                if selected != PRODUCER {
                    expected.push((CONSUMER, "Cook", "Compile"));
                }
                let findings = check(&xml);
                assert_eq!(findings.len(), expected.len(), "{xml}");
                for (finding, (element, node, missing)) in findings.iter().zip(expected) {
                    let start = xml.find(element).unwrap();
                    assert_eq!(
                        finding.location.span,
                        Some(Span::new(start, start + element.len())),
                        "{xml}"
                    );
                    assert_eq!(finding.rule_id, "unreal/buildgraph-undefined-ref");
                    assert_eq!(finding.severity, Severity::Error);
                    assert_eq!(finding.confidence, Confidence::High);
                    let message = format!(
                        "BuildGraph node `{node}` requires undefined node or aggregate `{missing}`"
                    );
                    assert_eq!(finding.message, message);
                    assert!(finding.fix.is_none());
                }
            }
        }
    }
}

#[test]
fn fallthrough_guards_use_properties_before_any_possible_arm_writes() {
    let xml = r#"<BuildGraph><Property Name="Ready" Value="true"/>
<Switch>
  <Case If="$(Unknown)"><Property Name="Ready" Value="false"/><Agent Name="A" Type="Win64"><Node Name="First"/></Agent></Case>
  <Case If="$(Ready)"><Agent Name="B" Type="Win64"><Node Name="Second"/></Agent></Case>
  <Default><Agent Name="C" Type="Win64"><Node Name="Fallback"/></Agent></Default>
</Switch>
<Aggregate Name="All" Requires="First;Second;Fallback"/>
</BuildGraph>"#;
    let findings = check(xml);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].message.contains("`Fallback`"));
    let uncertain = check(&xml.replace("$(Ready)", "$(Maybe)"));
    assert!(uncertain.is_empty(), "{uncertain:?}");
}

#[test]
fn nested_selection_skips_writes_and_inner_tags_but_not_siblings() {
    let xml = r##"<BuildGraph><Property Name="Enabled" Value="true"/>
<Switch><Case If="true"/><Default><Property Name="Enabled" Value="false"/></Default></Switch>
<Agent Name="A" Type="Win64">
  <Switch><Case If="$(Enabled)">
    <Node Name="Pack"><Switch><Case If="!false"><Copy Tag="#Live"/></Case>
      <Case If="true"><Copy Tag="#Dead"/></Case></Switch></Node>
  </Case><Default><Node Name="Pack" Requires="Pack"/></Default></Switch>
  <Node Name="Ship" Requires="Pack;#Live;#Dead"/>
</Agent></BuildGraph>"##;
    let findings = check(xml);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].message.contains("#Dead"));
}
