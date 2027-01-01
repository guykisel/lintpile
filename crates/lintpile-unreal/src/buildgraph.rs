//! Unreal `BuildGraph` XML semantic DAG and tag validator (`roxmltree` + `petgraph`).
//!
//! Validates `<BuildGraph>` XML files for:
//! - XML syntax errors with exact spans
//! - Duplicate `<Node>` / `<Aggregate>` names
//! - Undefined `Requires` targets (`Node`, `Aggregate`, or `#Tag` produced by no node)
//! - Dependency cycles via Kosaraju's Strongly Connected Components algorithm

mod activation;
mod condition;

use std::collections::{HashMap, HashSet};

use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, RuleCategory, Severity, Span, UnrealLinterConfig,
};
use petgraph::algo::kosaraju_scc;
use petgraph::graph::DiGraph;
use petgraph::visit::DfsPostOrder;
use roxmltree::{Document, Node};

use crate::{
    span_diag, SourceKind, LINTER_NAME, RULE_BG_CYCLE, RULE_BG_DUPLICATE_NODE,
    RULE_BG_INCOMPLETE_EXPANSION, RULE_BG_UNDEFINED_REF, RULE_BG_XML_ERROR,
};

#[derive(Debug, Clone)]
struct GraphNodeInfo {
    name: String,
    span: Span,
    requires: Vec<String>,
    produces: Vec<String>,
    kind: &'static str,
    origins: Vec<Span>,
}

impl GraphNodeInfo {
    fn with_origin(&self, ctx: &FileContext, diagnostic: Diagnostic) -> Diagnostic {
        self.origins
            .iter()
            .enumerate()
            .fold(diagnostic, |hit, (index, &origin)| {
                hit.with_related(
                    ctx.location(origin),
                    if index == 0 {
                        "Declared in this macro body"
                    } else {
                        "Nested expansion here"
                    },
                )
            })
    }
}

fn span(elem: Node<'_, '_>) -> Span {
    let range = elem.range();
    Span::new(range.start, range.end)
}

#[derive(Default)]
struct Declarations {
    nodes: Vec<GraphNodeInfo>,
    by_name: HashMap<String, usize>,
    producers: HashMap<String, Vec<usize>>,
    external_tags: HashSet<String>,
    gap: Option<Span>,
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
    let declarations = collect_graph_entities(ctx, doc.root_element(), &mut diagnostics);
    if let Some(site) = declarations.gap {
        // rule-source: unreal/buildgraph-incomplete-expansion coverage
        diagnostics.push(Diagnostic::new(
            RULE_BG_INCOMPLETE_EXPANSION, LINTER_NAME, Severity::Hint,
            "Unresolved BuildGraph expansion; missing references cannot be verified in this file",
            ctx.location(site),
        ).with_category(RuleCategory::Correctness).with_confidence(Confidence::High)
        .with_hint(Hint::new("Check macro definitions, arguments and activation in the preprocessed graph.")));
    }
    let graph = build_dependency_graph(ctx, &declarations, &mut diagnostics);
    detect_graph_cycles(ctx, &graph, &declarations.nodes, &mut diagnostics);
    diagnostics
}

fn collect_graph_entities(
    ctx: &FileContext,
    root: Node<'_, '_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Declarations {
    let mut activation = activation::Activation::read(root);
    let mut calls = std::mem::take(&mut activation.calls);
    let mut declarations = Declarations {
        gap: activation.gap,
        ..Declarations::default()
    };
    for elem in activation.elements(root) {
        let kind = match elem.tag_name().name() {
            "Expand" => {
                for node in calls.remove(&elem.id()).into_iter().flatten() {
                    declarations.record(ctx, node, diagnostics);
                }
                continue;
            }
            "Tag" => {
                if let Some(name) = elem.attribute("Name") {
                    declarations
                        .external_tags
                        .extend(split_semicolon_list(name).into_iter().map(normalize_tag));
                }
                continue;
            }
            "Node" => "Node",
            "Aggregate" => "Aggregate",
            _ => continue,
        };
        let Some(name) = elem
            .attribute("Name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let list = |raw: &str| {
            split_semicolon_list(raw)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut produces = elem.attribute("Produces").map_or_default(list);
        for tag in activation
            .elements(elem)
            .filter_map(|task| task.attribute("Tag"))
        {
            produces.extend(list(tag));
        }
        declarations.record(
            ctx,
            GraphNodeInfo {
                name: name.to_owned(),
                span: span(elem),
                origins: Vec::new(),
                kind,
                requires: elem.attribute("Requires").map_or_default(list),
                produces,
            },
            diagnostics,
        );
    }
    declarations
}

impl Declarations {
    // rule-source: unreal/buildgraph-duplicate-node unique
    fn record(
        &mut self,
        ctx: &FileContext,
        node: GraphNodeInfo,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let key = node.name.to_ascii_lowercase();
        if let Some(&prev_idx) = self.by_name.get(&key) {
            let duplicate = Diagnostic::new(
                RULE_BG_DUPLICATE_NODE,
                LINTER_NAME,
                Severity::Error,
                format!("Duplicate BuildGraph {} name `{}`", node.kind, node.name),
                ctx.location(node.span),
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High)
            .with_related(
                ctx.location(self.nodes[prev_idx].span),
                "Previously defined here",
            )
            .with_hint(Hint::new(
                "Give each `<Node>` and `<Aggregate>` a unique `Name` within the BuildGraph.",
            ));
            diagnostics.push(node.with_origin(ctx, duplicate));
            return;
        }
        let idx = self.nodes.len();
        for tag in &node.produces {
            self.producers
                .entry(normalize_tag(tag))
                .or_default()
                .push(idx);
        }
        self.by_name.insert(key, idx);
        self.nodes.push(node);
    }
}

fn build_dependency_graph(
    ctx: &FileContext,
    declarations: &Declarations,
    diagnostics: &mut Vec<Diagnostic>,
) -> DiGraph<usize, ()> {
    let nodes = &declarations.nodes;
    let mut graph = DiGraph::new();
    let indices: Vec<_> = (0..nodes.len()).map(|i| graph.add_node(i)).collect();
    let mut targets = Vec::new();
    for (src, info) in nodes.iter().enumerate() {
        for req in &info.requires {
            resolve_requirement(ctx, info, req, declarations, &mut targets, diagnostics);
        }
        // DiGraph exposes newest edges first. DfsPostOrder pushes those
        // neighbors onto a stack, so insert in reverse to keep the original
        // last-requirement-first search without reversing error reporting.
        for dst in targets.drain(..).rev() {
            graph.add_edge(indices[src], indices[dst], ());
        }
    }
    graph
}

// rule-source: unreal/buildgraph-undefined-ref lookup
fn resolve_requirement(
    ctx: &FileContext,
    info: &GraphNodeInfo,
    req: &str,
    declarations: &Declarations,
    targets: &mut Vec<usize>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    // Skip BuildGraph property expressions like `$(DynamicDep)` which resolve at runtime.
    if req.contains("$(") {
        return;
    }
    if req.starts_with('#') {
        let norm = normalize_tag(req);
        if let Some(producers) = declarations.producers.get(&norm) {
            targets.extend_from_slice(producers);
        } else if declarations.gap.is_none() && !declarations.external_tags.contains(&norm) {
            emit_undefined_ref(ctx, info, req, "tag", diagnostics);
        }
        return;
    }

    let key = req.to_ascii_lowercase();
    if let Some(&target_idx) = declarations.by_name.get(&key) {
        targets.push(target_idx);
    } else if declarations.gap.is_none() {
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
    diagnostics.push(info.with_origin(ctx,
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
    ));
}

// The former SCC traversal highlighted the first member to finish DFS.
// Component order is not a source location contract. Recover that rank
// iteratively across the whole graph, including edges entering a cycle.
fn finish_order(graph: &DiGraph<usize, ()>) -> Vec<usize> {
    let mut dfs = DfsPostOrder::empty(graph);
    let mut order = vec![0; graph.node_count()];
    let mut rank = 0;
    for root in graph.node_indices() {
        dfs.move_to(root);
        while let Some(node) = dfs.next(graph) {
            order[node.index()] = rank;
            rank += 1;
        }
    }
    order
}

// rule-source: unreal/buildgraph-cycle kosaraju
fn detect_graph_cycles(
    ctx: &FileContext,
    graph: &DiGraph<usize, ()>,
    nodes: &[GraphNodeInfo],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let order = std::cell::LazyCell::new(|| finish_order(graph));
    for scc in kosaraju_scc(graph) {
        let anchor = match scc.as_slice() {
            [node] if graph.contains_edge(*node, *node) => *node,
            [_, _, ..] => {
                let Some(&first) = scc.iter().min_by_key(|n| order[n.index()]) else {
                    continue;
                };
                first
            }
            _ => continue,
        };
        let mut names: Vec<_> = scc.iter().map(|&n| nodes[graph[n]].name.as_str()).collect();
        names.sort_unstable();
        let loc = ctx.location(nodes[graph[anchor]].span);

        diagnostics.push(nodes[graph[anchor]].with_origin(ctx,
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
        ));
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
    mod conditions;
    mod invocations;
    mod model;
    mod scopes;
    mod switches;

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
