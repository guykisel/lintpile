use super::check;
use crate::{RULE_BG_CYCLE, RULE_BG_DUPLICATE_NODE, RULE_BG_UNDEFINED_REF};
use std::fmt::Write as _;

#[test]
fn macro_names_are_not_outputs_and_only_live_calls_produce_tags() {
    for name in ["Cook", "Bake", "Task"] {
        for output in [None, Some("#Cook"), Some("#Bake")] {
            let body = output.map_or_else(String::new, |tag| {
                format!(r#"<Node Name="Make" Produces="{tag}"/>"#)
            });
            for active in [None, Some(false), Some(true)] {
                let call = active.map_or_else(String::new, |flag| {
                    format!(r#"<Expand Name="{name}" If="{flag}"/>"#)
                });
                let xml = format!(
                    r##"<BuildGraph><Macro Name="{name}">{body}</Macro>
<Agent Name="A" Type="Win64">{call}<Node Name="Use" Requires="#Cook;#Bake"/></Agent></BuildGraph>"##
                );
                let mut findings = check(&xml).into_iter();
                for tag in ["#Cook", "#Bake"] {
                    if active == Some(true) && output == Some(tag) {
                        continue;
                    }
                    let hit = findings.next().unwrap_or_else(|| panic!("{xml}"));
                    assert_eq!(hit.rule_id, RULE_BG_UNDEFINED_REF);
                    assert!(hit.message.contains(tag), "{xml}");
                }
                assert!(findings.next().is_none(), "{xml}");
            }
        }
    }
}

#[test]
fn repeated_calls_are_distinct_producers_and_dependency_sources() {
    for left in [None, Some(false), Some(true)] {
        for right in [None, Some(false), Some(true)] {
            let live = [left, right]
                .into_iter()
                .filter(|x| *x == Some(true))
                .count();
            let mut calls = String::new();
            for flag in [left, right].into_iter().flatten() {
                write!(calls, r#"<Expand Name="Task" If="{flag}"/>"#).unwrap();
            }
            for output in ["#Cook", "#Else"] {
                for back in ["", "Use"] {
                    assert_call_graph(&calls, live, output, back);
                }
            }
        }
    }
}

fn assert_call_graph(calls: &str, live: usize, output: &str, back: &str) {
    let xml = format!(
        r##"<BuildGraph><Macro Name="Task"><Node Name="Make" Produces="{output}" Requires="{back}"/></Macro>
<Agent Name="A" Type="Win64">{calls}<Node Name="Use" Requires="#Cook"/></Agent></BuildGraph>"##
    );
    let findings = check(&xml);
    let mut expected = vec![];
    if live == 2 {
        expected.push(RULE_BG_DUPLICATE_NODE);
    }
    if live == 0 || output != "#Cook" {
        expected.push(RULE_BG_UNDEFINED_REF);
    } else if !back.is_empty() {
        expected.push(RULE_BG_CYCLE);
    }
    let actual: Vec<_> = findings.iter().map(|d| d.rule_id.as_str()).collect();
    assert_eq!(actual, expected, "{xml}");
    if live == 2 {
        let hit = &findings[0];
        assert_eq!(
            hit.location.span.unwrap().start,
            xml.rfind("<Expand").unwrap()
        );
        for target in ["<Expand", "<Node"] {
            let at = xml.find(target).unwrap();
            assert!(hit
                .related
                .iter()
                .any(|r| r.location.span.unwrap().start == at));
        }
    }
}

#[test]
fn arguments_bind_at_each_call_and_optional_values_default_to_empty() {
    let xml = r##"<BuildGraph><Macro Name="Build" Arguments="Item;Dep" OptionalArguments="Suffix">
<Node Name="Make$(Item)$(Suffix)" Requires="$(Dep)" Produces="#$(Item)"/></Macro>
<Property Name="First" Value="A"/><Agent Name="A" Type="Win64">
<Expand Name="Build" Item="$(First)" Dep=""/>
<Expand Name="Build" Item="B" Dep="#A" Suffix="2"/>
<Node Name="Use" Requires="MakeA;MakeB2;#B"/></Agent></BuildGraph>"##;
    let findings = check(xml);
    assert!(findings.is_empty(), "{findings:?}");
    let broken = xml.replace("Dep=\"#A\"", "Dep=\"#Bad\"");
    let findings = check(&broken);
    assert_eq!(findings.len(), 1, "{findings:?}");
    let hit = &findings[0];
    assert_eq!(hit.rule_id, RULE_BG_UNDEFINED_REF);
    assert!(hit.message.contains("#Bad"));
    assert_eq!(
        hit.location.span.unwrap().start,
        broken.rfind("<Expand").unwrap()
    );
    assert_eq!(
        hit.related[0].location.span.unwrap().start,
        broken.find("<Node").unwrap()
    );
}

#[test]
fn nested_calls_shadow_arguments_and_restore_the_callers_values() {
    let xml = r##"<BuildGraph>
<Property Name="Key" Value="false"/><Property Name="Entry" Value="Outer"/>
<Macro Name="Inner" Arguments="Key"><Node Name="$(Key)" If="$(On)"><Copy Tag="#$(Key)"/></Node></Macro>
<Macro Name="Outer" Arguments="Key;On"><Expand Name="Inner" Key="$(Key)1"/>
<Node Name="$(Key)2" Requires="#$(Key)1"/></Macro>
<Agent Name="A" Type="Win64"><Expand Name="$(Entry)" Key="X" On="true"/>
<Node Name="X2" If="$(Key)"/><Node Name="Use" Requires="X1;X2"/></Agent></BuildGraph>"##;
    assert_eq!(check(xml), [] as [lintpile_core::Diagnostic; 0]);
    let off = xml.replace("On=\"true\"", "On=\"false\"");
    let hits = check(&off);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|h| h.rule_id == RULE_BG_UNDEFINED_REF));
    assert!(hits[0].message.contains("#X1"));
    assert!(hits[1].message.contains("`X1`"));
}

#[test]
fn unresolved_calls_are_not_empty_or_partially_committed() {
    for call in [
        r#"<Expand Name="Missing"/>"#,
        r#"<Expand Name="$(Missing)"/>"#,
        r#"<Expand Name="Task"/>"#,
        r#"<Expand Name="Task" Arg="$(Unknown)"/>"#,
        r#"<Expand Name="Task" Arg="Value" If="$(Unknown)"/>"#,
        r#"<Expand Name="Loop"/>"#,
    ] {
        let xml = format!(
            r##"<BuildGraph><Macro Name="Task" Arguments="Arg"><Node Name="Known"/></Macro>
<Macro Name="Loop"><Node Name="Known"/><Expand Name="Loop"/></Macro>
<Agent Name="A" Type="Win64">{call}<Node Name="Known" Requires="#Missing;Known"/><Node Name="Other"/><Node Name="Other"/></Agent></BuildGraph>"##
        );
        let hits = check(&xml);
        assert_eq!(
            hits.iter().map(|h| h.rule_id.as_str()).collect::<Vec<_>>(),
            [
                RULE_BG_DUPLICATE_NODE,
                crate::RULE_BG_INCOMPLETE_EXPANSION,
                RULE_BG_CYCLE
            ],
            "{xml}"
        );
        assert_eq!(
            hits[1].location.span.unwrap().start,
            xml.rfind(call).unwrap()
        );
    }
}

#[test]
fn an_unknown_call_invalidates_even_when_missing_references_are_suppressed() {
    let hits = check(
        r#"<BuildGraph><Property Name="Flag" Value="false"/><Expand Name="Override"/>
<Agent Name="A" Type="Win64"><Node Name="Pack" If="$(Flag)" Requires="Pack"/></Agent></BuildGraph>"#,
    );
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0].rule_id, crate::RULE_BG_INCOMPLETE_EXPANSION);
    assert_eq!(hits[1].rule_id, RULE_BG_CYCLE);
    assert_eq!(
        check(r#"<BuildGraph><Expand Name="Missing" If="false"/></BuildGraph>"#),
        [] as [lintpile_core::Diagnostic; 0]
    );
}

#[test]
fn nested_call_limit_is_inclusive_and_reports_the_outer_site() {
    for depth in [16, 17] {
        let mut xml = String::from(
            r#"<BuildGraph><Macro Name="M0"><Node Name="Make" Requires="Absent"/></Macro>"#,
        );
        for i in 1..depth {
            write!(
                xml,
                r#"<Macro Name="M{i}"><Expand Name="M{}"/></Macro>"#,
                i - 1
            )
            .unwrap();
        }
        write!(
            xml,
            r#"<Agent Name="A" Type="Win64"><Expand Name="M{}"/></Agent></BuildGraph>"#,
            depth - 1
        )
        .unwrap();
        let hits = check(&xml);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = &hits[0];
        assert_eq!(
            hit.location.span.unwrap().start,
            xml.rfind("<Expand").unwrap()
        );
        if depth == 16 {
            assert_eq!(hit.rule_id, RULE_BG_UNDEFINED_REF);
            assert_eq!(hit.related.len(), depth);
        } else {
            assert_eq!(hit.rule_id, crate::RULE_BG_INCOMPLETE_EXPANSION);
        }
    }
}
