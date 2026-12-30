//! Unreal `BuildGraph` XML semantic DAG and tag validator (`roxmltree` + `petgraph`).
//!
//! Validates `<BuildGraph>` XML files for:
//! - XML syntax errors with exact spans
//! - Duplicate `<Node>` / `<Aggregate>` names
//! - Undefined `Requires` targets (`Node`, `Aggregate`, or `#Tag` produced by no node)
//! - Dependency cycles via Tarjan's Strongly Connected Components algorithm

use std::collections::{HashMap, HashSet};

use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, RuleCategory, Severity, Span, UnrealLinterConfig,
};
use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use roxmltree::{Document, Node};

use crate::{
    span_diag, SourceKind, LINTER_NAME, RULE_BG_CYCLE, RULE_BG_DUPLICATE_NODE,
    RULE_BG_UNDEFINED_REF, RULE_BG_XML_ERROR,
};

#[derive(Debug, Clone)]
struct GraphNodeInfo {
    name: String,
    span: Span,
    requires: Vec<String>,
}

// rule-source: unreal/buildgraph-xml-error parse
pub fn check_buildgraph_file(ctx: &FileContext, cfg: &UnrealLinterConfig) -> Vec<Diagnostic> {
    let Some(text) = SourceKind::Xml.text(ctx, cfg) else {
        return Vec::new();
    };
    if !text.contains("<BuildGraph") {
        return Vec::new();
    }

    let doc = match Document::parse(text) {
        Ok(d) => d,
        Err(err) => {
            let span = xml_error_span(text, err.pos());
            return vec![span_diag(
                ctx,
                RULE_BG_XML_ERROR,
                Severity::Error,
                RuleCategory::Correctness,
                format!("Invalid BuildGraph XML: {err}"),
                span,
            )
            .with_hint(Hint::new(
                "Fix the XML syntax error so Unreal AutomationTool (`RunUAT BuildGraph`) can parse this graph.",
            ))];
        }
    };

    if doc.root_element().tag_name().name() != "BuildGraph" {
        return Vec::new();
    }

    validate_buildgraph_doc(ctx, &doc)
}

fn validate_buildgraph_doc(ctx: &FileContext, doc: &Document<'_>) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut nodes: Vec<GraphNodeInfo> = Vec::new();
    let mut node_by_name: HashMap<String, usize> = HashMap::new();
    let mut tag_producers: HashMap<String, Vec<usize>> = HashMap::new();
    let mut external_tags: HashSet<String> = HashSet::new();

    collect_graph_entities(
        ctx,
        doc.root_element(),
        &mut nodes,
        &mut node_by_name,
        &mut tag_producers,
        &mut external_tags,
        &mut diagnostics,
    );

    let (graph, idx_map) = build_dependency_graph(
        ctx,
        &nodes,
        &node_by_name,
        &tag_producers,
        &external_tags,
        &mut diagnostics,
    );

    detect_graph_cycles(ctx, &graph, &nodes, &idx_map, &mut diagnostics);
    diagnostics
}

// Descendants are in document order. Skip the entire byte range of a disabled
// element without climbing the ancestor chain for every task. Preserve the
// existing treatment of nonliteral conditions until we have invocation inputs.
fn graph_elements<'a, 'input: 'a>(
    root: Node<'a, 'input>,
) -> impl Iterator<Item = Node<'a, 'input>> {
    let mut skip_until = 0;
    root.descendants()
        .filter(Node::is_element)
        .filter(move |elem| {
            let range = elem.range();
            if range.start < skip_until {
                return false;
            }
            if elem
                .attribute("If")
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("false"))
            {
                skip_until = range.end;
                return false;
            }
            true
        })
}

// rule-source: unreal/buildgraph-duplicate-node unique
fn collect_graph_entities(
    ctx: &FileContext,
    root: Node<'_, '_>,
    nodes: &mut Vec<GraphNodeInfo>,
    node_by_name: &mut HashMap<String, usize>,
    tag_producers: &mut HashMap<String, Vec<usize>>,
    external_tags: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for elem in graph_elements(root) {
        let tag = elem.tag_name().name();
        if tag == "Tag" || tag == "Expand" {
            if let Some(name) = elem.attribute("Name") {
                for t in split_semicolon_list(name) {
                    external_tags.insert(normalize_tag(t));
                }
            }
            continue;
        }
        if tag != "Node" && tag != "Aggregate" {
            continue;
        }
        let Some(name) = elem
            .attribute("Name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let range = elem.range();
        let span = Span::new(range.start, range.end);
        let key = name.to_ascii_lowercase();

        if let Some(&prev_idx) = node_by_name.get(&key) {
            let prev_span = nodes[prev_idx].span;
            let loc = ctx.location(span);
            let prev_loc = ctx.location(prev_span);
            diagnostics.push(
                Diagnostic::new(
                    RULE_BG_DUPLICATE_NODE,
                    LINTER_NAME,
                    Severity::Error,
                    format!("Duplicate BuildGraph {tag} name `{name}`"),
                    loc,
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_related(prev_loc, "Previously defined here")
                .with_hint(Hint::new(
                    "Give each `<Node>` and `<Aggregate>` a unique `Name` within the BuildGraph.",
                )),
            );
            continue;
        }

        let requires = elem
            .attribute("Requires")
            .map_or_default(split_semicolon_list)
            .into_iter()
            .map(ToString::to_string)
            .collect();
        let produces = elem
            .attribute("Produces")
            .map_or_default(split_semicolon_list);

        let idx = nodes.len();
        for prod in produces {
            tag_producers
                .entry(normalize_tag(prod))
                .or_default()
                .push(idx);
        }
        collect_inner_tag_outputs(elem, idx, tag_producers);

        node_by_name.insert(key, idx);
        nodes.push(GraphNodeInfo {
            name: name.to_string(),
            span,
            requires,
        });
    }
}

fn collect_inner_tag_outputs(
    node_elem: Node<'_, '_>,
    node_idx: usize,
    tag_producers: &mut HashMap<String, Vec<usize>>,
) {
    for child in graph_elements(node_elem) {
        if let Some(tag_attr) = child.attribute("Tag") {
            for t in split_semicolon_list(tag_attr) {
                tag_producers
                    .entry(normalize_tag(t))
                    .or_default()
                    .push(node_idx);
            }
        }
    }
}

fn build_dependency_graph(
    ctx: &FileContext,
    nodes: &[GraphNodeInfo],
    node_by_name: &HashMap<String, usize>,
    tag_producers: &HashMap<String, Vec<usize>>,
    external_tags: &HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (DiGraph<usize, ()>, HashMap<usize, NodeIndex>) {
    let mut graph = DiGraph::<usize, ()>::new();
    let mut idx_map = HashMap::new();
    for idx in 0..nodes.len() {
        idx_map.insert(idx, graph.add_node(idx));
    }

    for (src_idx, info) in nodes.iter().enumerate() {
        for req in &info.requires {
            add_requirement_edges(
                ctx,
                src_idx,
                info,
                req,
                node_by_name,
                tag_producers,
                external_tags,
                &idx_map,
                &mut graph,
                diagnostics,
            );
        }
    }

    (graph, idx_map)
}

#[allow(clippy::too_many_arguments)]
// rule-source: unreal/buildgraph-undefined-ref lookup
fn add_requirement_edges(
    ctx: &FileContext,
    src_idx: usize,
    info: &GraphNodeInfo,
    req: &str,
    node_by_name: &HashMap<String, usize>,
    tag_producers: &HashMap<String, Vec<usize>>,
    external_tags: &HashSet<String>,
    idx_map: &HashMap<usize, NodeIndex>,
    graph: &mut DiGraph<usize, ()>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    // Skip BuildGraph property expressions like `$(DynamicDep)` which resolve at runtime.
    if req.contains("$(") {
        return;
    }
    if req.starts_with('#') {
        let norm = normalize_tag(req);
        if let Some(producers) = tag_producers.get(&norm) {
            for &prod_idx in producers {
                graph.add_edge(idx_map[&src_idx], idx_map[&prod_idx], ());
            }
        } else if !external_tags.contains(&norm) {
            emit_undefined_ref(ctx, info, req, "tag", diagnostics);
        }
        return;
    }

    let key = req.to_ascii_lowercase();
    if let Some(&target_idx) = node_by_name.get(&key) {
        graph.add_edge(idx_map[&src_idx], idx_map[&target_idx], ());
    } else {
        emit_undefined_ref(ctx, info, req, "node or aggregate", diagnostics);
    }
}

fn emit_undefined_ref(
    ctx: &FileContext,
    info: &GraphNodeInfo,
    req: &str,
    kind: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let loc = ctx.location(info.span);
    diagnostics.push(
        Diagnostic::new(
            RULE_BG_UNDEFINED_REF,
            LINTER_NAME,
            Severity::Error,
            format!(
                "BuildGraph node `{}` requires undefined {kind} `{req}`",
                info.name
            ),
            loc,
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)
        .with_hint(
            Hint::new("Verify the spelling in `Requires=\"...\"` or ensure an upstream `<Node>` declares this name/tag.")
                .with_steps([
                    format!("Check that `{req}` is defined in this BuildGraph or produced via `Produces=\"{req}\"`."),
                    "If the reference comes from an `<Include>`d BuildGraph fragment, check the included file.".to_string(),
                ]),
        ),
    );
}

// rule-source: unreal/buildgraph-cycle tarjan
fn detect_graph_cycles(
    ctx: &FileContext,
    graph: &DiGraph<usize, ()>,
    nodes: &[GraphNodeInfo],
    idx_map: &HashMap<usize, NodeIndex>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for scc in tarjan_scc(graph) {
        let is_cycle = match scc.as_slice() {
            [] => false,
            [node] => graph.contains_edge(*node, *node),
            [_, _, ..] => true,
        };
        if !is_cycle {
            continue;
        }
        let mut names: Vec<&str> = scc
            .iter()
            .filter_map(|&n_idx| graph.node_weight(n_idx).map(|&i| nodes[i].name.as_str()))
            .collect();
        names.sort_unstable();

        let Some(&first_weight) = scc.first().and_then(|n| graph.node_weight(*n)) else {
            continue;
        };
        let first = &nodes[first_weight];
        let loc = ctx.location(first.span);
        let _ = idx_map;

        diagnostics.push(
            Diagnostic::new(
                RULE_BG_CYCLE,
                LINTER_NAME,
                Severity::Error,
                format!(
                    "BuildGraph dependency cycle; group members: {}",
                    names.join(", ")
                ),
                loc,
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High)
            .with_hint(Hint::new(
                "Break the cycle in `Requires`/`Produces` so BuildGraph forms a valid Directed Acyclic Graph (DAG).",
            )),
        );
    }
}

fn split_semicolon_list(raw: &str) -> Vec<&str> {
    raw.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('#') {
        trimmed.to_ascii_lowercase()
    } else {
        format!("#{}", trimmed.to_ascii_lowercase())
    }
}

fn xml_error_span(text: &str, pos: roxmltree::TextPos) -> Span {
    let mut offset = 0usize;
    // lintpile-ignore-next-line[project/physical-line-syntax]: Translate an XML parser row and column into a byte span.
    for (current_line, raw_line) in (1u32..).zip(text.split_inclusive('\n')) {
        if current_line == pos.row {
            let Some((column, ch)) = raw_line
                .char_indices()
                .nth(pos.col.saturating_sub(1) as usize)
            else {
                let end = offset + raw_line.len();
                return Span::new(end, end);
            };
            let start = offset + column;
            return Span::new(start, start + ch.len_utf8());
        }
        offset += raw_line.len();
    }
    Span::new(text.len(), text.len())
}

#[cfg(test)]
mod tests {
    mod model;

    use camino::Utf8PathBuf;
    use lintpile_core::{FileContext, UnrealLinterConfig};
    use proptest::prelude::*;

    use super::*;

    fn check(xml: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(
            "Build.xml".into(),
            "Build.xml".into(),
            xml.as_bytes().to_vec(),
        );
        check_buildgraph_file(&ctx, &UnrealLinterConfig::default())
    }

    #[test]
    fn literal_false_matches_omitting_a_producer_or_consumer() {
        for (producer, consumer, missing) in [
            ("true", "true", false),
            ("false", "true", true),
            ("true", "false", false),
            ("false", "false", false),
            ("$(Enabled)", "true", false),
        ] {
            let xml = format!(
                r#"<BuildGraph><Agent Name="Build" Type="Win64">
<Node Name="Compile" If="{producer}"/>
<Node Name="Cook" Requires="Compile" If="{consumer}"/>
</Agent></BuildGraph>"#
            );
            let findings = check(&xml);
            assert_eq!(findings.len(), usize::from(missing), "{xml}");
            if missing {
                assert_eq!(findings[0].rule_id, RULE_BG_UNDEFINED_REF);
                assert!(findings[0].message.contains("Cook"));
                assert!(findings[0].message.contains("Compile"));
            }
        }
        let findings = check(
            r#"<BuildGraph><Aggregate Name="Off" Requires="Absent" If="false"/></BuildGraph>"#,
        );
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn inactive_subtrees_contribute_no_edges_names_or_tags() {
        let xml = r##"<BuildGraph>
<Agent Name="Off" Type="Win64" If=" False ">
  <Node Name="A" Requires="B" Produces="#Asset"/>
  <Tag Name="#External"/>
</Agent>
<Agent Name="On" Type="Win64">
  <Node Name="A"><Do If="false"><Copy Tag="#Inner"/></Do><Copy Tag="#Live"/></Node>
  <Node Name="B" Requires="A;#Asset;#Inner;#External;#Live"/>
</Agent></BuildGraph>"##;
        let findings = check(xml);
        assert_eq!(findings.len(), 3, "{findings:?}");
        for tag in ["#Asset", "#Inner", "#External"] {
            assert!(findings
                .iter()
                .any(|d| d.rule_id == RULE_BG_UNDEFINED_REF && d.message.contains(tag)));
        }
    }

    #[test]
    fn valid_buildgraph_dag_produces_zero_diagnostics() {
        let xml = r##"<?xml version="1.0" encoding="utf-8"?>
<BuildGraph xmlns="http://www.epicgames.com/BuildGraph">
  <Agent Name="Compile" Type="Win64">
    <Node Name="Compile Editor" Produces="#EditorBinaries">
      <Compile Target="LyraEditor" Platform="Win64" Configuration="Development"/>
    </Node>
    <Node Name="Cook Content" Requires="#EditorBinaries;Compile Editor" Produces="#Cooked">
      <Cook Project="Lyra.uproject" Platform="Win64"/>
    </Node>
  </Agent>
  <Aggregate Name="Build And Cook" Requires="Cook Content;#Cooked"/>
</BuildGraph>
"##;
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("Build/Graph/CI.xml"),
            Utf8PathBuf::from("Build/Graph/CI.xml"),
            xml.as_bytes().to_vec(),
        );
        let diags = check_buildgraph_file(&ctx, &UnrealLinterConfig::default());
        assert!(diags.is_empty(), "unexpected diags: {diags:?}");
    }

    #[test]
    fn singleton_cycle_requires_a_self_reference() {
        let diags = check(
            r#"<BuildGraph>
  <Node Name="Cook" Requires="Cook"/>
  <Node Name="Stage" Requires="Cook"/>
</BuildGraph>"#,
        );
        assert!(matches!(diags.as_slice(), [cycle]
            if cycle.rule_id == RULE_BG_CYCLE && cycle.message.ends_with("Cook")));
    }

    #[test]
    fn detects_cycle_duplicate_and_undefined_tag() {
        let xml = r##"<BuildGraph>
  <Agent Name="Win64" Type="Win64">
    <Node Name="NodeA" Requires="NodeB;#MissingTag" Produces="#TagA"/>
    <Node Name="NodeB" Requires="#TagA"/>
    <Node Name="NodeA"/>
  </Agent>
</BuildGraph>
"##;
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("Build/Broken.xml"),
            Utf8PathBuf::from("Build/Broken.xml"),
            xml.as_bytes().to_vec(),
        );
        let diags = check_buildgraph_file(&ctx, &UnrealLinterConfig::default());
        let ids: Vec<&str> = diags.iter().map(|d| d.rule_id.as_str()).collect();
        assert!(ids.contains(&RULE_BG_CYCLE), "ids={ids:?}");
        assert!(ids.contains(&RULE_BG_DUPLICATE_NODE), "ids={ids:?}");
        assert!(ids.contains(&RULE_BG_UNDEFINED_REF), "ids={ids:?}");
    }

    #[test]
    fn xml_error_at_eof_stays_at_eof() {
        for (text, row, col) in [("é", 1, 2), ("é\n", 2, 1), ("", 1, 1)] {
            let span = xml_error_span(text, roxmltree::TextPos { row, col });
            assert_eq!(span, Span::new(text.len(), text.len()));
        }
    }

    #[test]
    fn detects_malformed_xml() {
        let xml = "<BuildGraph><Node Name=\"Unclosed\"></BuildGraph>";
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("Build/Invalid.xml"),
            Utf8PathBuf::from("Build/Invalid.xml"),
            xml.as_bytes().to_vec(),
        );
        let diags = check_buildgraph_file(&ctx, &UnrealLinterConfig::default());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, RULE_BG_XML_ERROR);
    }

    proptest! {
        #[test]
        fn buildgraph_validator_never_panics(body in ".*") {
            let xml = format!("<BuildGraph>{body}</BuildGraph>");
            let ctx = FileContext::from_bytes(
                Utf8PathBuf::from("Build/Fuzz.xml"),
                Utf8PathBuf::from("Build/Fuzz.xml"),
                xml.into_bytes(),
            );
            let _ = check_buildgraph_file(&ctx, &UnrealLinterConfig::default());
        }
    }
}
