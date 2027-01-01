//! Bounded comparison for literal node references, not UAT scheduling or expansion.
use super::check;
use lintpile_core::{Confidence, LineCol, Location, Severity, Span};

#[derive(Clone, Copy)]
enum Layout {
    Plain,
    Reversed,
    Spaced,
    Renamed,
}

#[test]
fn missing_requirements_match_the_active_nodes() {
    // An omitted node and a declared but disabled node should behave alike.
    let states = [None, Some(false), Some(true)];
    for layout in [
        Layout::Plain,
        Layout::Reversed,
        Layout::Spaced,
        Layout::Renamed,
    ] {
        for first in states {
            for second in states {
                for active in [true, false] {
                    check_references(layout, [first, second], active);
                }
            }
        }
    }
}

fn check_references(layout: Layout, states: [Option<bool>; 2], active: bool) {
    let [a, b, consumer] = match layout {
        Layout::Renamed => ["Shaders", "Textures", "Package"],
        Layout::Plain | Layout::Reversed | Layout::Spaced => ["Compile", "Build", "Cook"],
    };
    let producers = [(a, states[0]), (b, states[1])];
    let choices: [&[&str]; 4] = [&[], &[a], &[b], &[a, b]];
    for requires in choices {
        // Derive the multiset before rendering. After cannot add a required dependency.
        let mut expected = Vec::new();
        for (name, state) in producers {
            if active && requires.contains(&name) && state != Some(true) {
                expected.push(format!(
                    "BuildGraph node `{consumer}` requires undefined node or aggregate `{name}`"
                ));
            }
        }
        expected.sort();
        for after in choices {
            let (xml, location) = render(layout, producers, consumer, active, requires, after);
            let mut actual = Vec::new();
            for d in check(&xml) {
                assert_eq!(d.rule_id, "unreal/buildgraph-undefined-ref", "{xml}");
                assert_eq!(d.severity, Severity::Error, "{xml}");
                assert_eq!(d.confidence, Confidence::High, "{xml}");
                assert_eq!(d.location, location, "{xml}");
                assert!(d.fix.is_none(), "{xml}");
                actual.push(d.message);
            }
            actual.sort();
            assert_eq!(actual, expected, "{xml}");
        }
    }
}

fn render(
    layout: Layout,
    producers: [(&str, Option<bool>); 2],
    consumer: &str,
    active: bool,
    requires: &[&str],
    after: &[&str],
) -> (String, Location) {
    let (gap, separator) = match layout {
        Layout::Spaced => ("\r\n    ", " ; "),
        Layout::Plain | Layout::Reversed | Layout::Renamed => ("", ";"),
    };
    let mut nodes = Vec::new();
    for (name, state) in producers {
        if let Some(enabled) = state {
            nodes.push(format!(r#"{gap}<Node Name="{name}" If="{enabled}"/>"#));
        }
    }
    let attribute = |key: &str, names: &[&str]| {
        if names.is_empty() {
            String::new()
        } else {
            format!(r#" {key}="{}""#, names.join(separator))
        }
    };
    let element = format!(
        r#"<Node Name="{consumer}" If="{active}"{}{}/>"#,
        attribute("Requires", requires),
        attribute("After", after),
    );
    let header = r#"<BuildGraph><Agent Name="Tools" Type="Win64">"#;
    let (prefix, suffix) = match layout {
        Layout::Reversed => {
            nodes.reverse();
            (header.to_owned(), nodes.concat())
        }
        Layout::Plain | Layout::Spaced | Layout::Renamed => {
            (format!("{header}{}{gap}", nodes.concat()), String::new())
        }
    };
    let position = match layout {
        Layout::Spaced => LineCol {
            line: nodes.len() + 2,
            column: 5,
        },
        Layout::Plain | Layout::Reversed | Layout::Renamed => LineCol {
            line: 1,
            column: prefix.len() + 1,
        },
    };
    let span = Span::new(prefix.len(), prefix.len() + element.len());
    let xml = format!("{prefix}{element}{suffix}</Agent></BuildGraph>");
    (
        xml,
        Location::file("Build.xml").with_span(span, Some(position)),
    )
}

#[test]
fn cycle_groups_match_mutual_reachability() {
    use std::fmt::Write;

    // All directed three-node graphs, including loops. Duplicate each edge:
    // repeated prerequisites cannot add a cycle or duplicate a diagnostic.
    let names = ["A", "B", "C"];
    for mask in 0..512 {
        let mut paths = [[false; 3]; 3];
        let mut xml = String::from("<BuildGraph>");
        for (i, name) in names.iter().enumerate() {
            let mut deps = Vec::new();
            for (j, dep) in names.iter().enumerate() {
                if mask & (1 << (3 * i + j)) != 0 {
                    paths[i][j] = true;
                    deps.extend([*dep, *dep]);
                }
            }
            write!(
                xml,
                r#"<Node Name="{name}" Requires="{}"/>"#,
                deps.join(";")
            )
            .unwrap();
        }
        xml.push_str("</BuildGraph>");
        let expected = expected_cycles(names, paths);
        let mut actual: Vec<_> = check(&xml)
            .into_iter()
            .map(|d| {
                assert_eq!(d.rule_id, "unreal/buildgraph-cycle");
                d.message
            })
            .collect();
        actual.sort();
        assert_eq!(actual, expected, "{xml}");
    }
}

fn expected_cycles(names: [&str; 3], mut paths: [[bool; 3]; 3]) -> Vec<String> {
    // Nonempty paths only: a singleton requires a self edge.
    for k in 0..3 {
        for i in 0..3 {
            for j in 0..3 {
                paths[i][j] |= paths[i][k] && paths[k][j];
            }
        }
    }
    let mut expected = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let group: Vec<_> = (0..3)
            .filter(|&j| paths[i][j] && paths[j][i])
            .map(|j| names[j])
            .collect();
        if group.first() == Some(name) {
            expected.push(format!(
                "BuildGraph dependency cycle; group members: {}",
                group.join(", ")
            ));
        }
    }
    expected
}

#[test]
fn cycle_spans_keep_the_first_finished_member() {
    for (deps, anchor) in [("B", "B"), ("B;C", "C"), ("C;B", "B"), ("B;C;B", "B")] {
        let xml = format!(
            r#"<BuildGraph><Node Name="A" Requires="{deps}"/><Node Name="B" Requires="A"/><Node Name="C" Requires="A"/></BuildGraph>"#
        );
        let hits = check(&xml);
        let [hit] = hits.as_slice() else {
            panic!("{hits:?}")
        };
        let span = hit.location.span.unwrap();
        assert_eq!(
            &xml[span.start..span.end],
            format!(r#"<Node Name="{anchor}" Requires="A"/>"#)
        );
    }
}
