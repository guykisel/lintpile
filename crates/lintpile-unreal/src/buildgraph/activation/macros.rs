//! Bounded local expansions. Only commit a call's declarations if the
//! whole body is understood. Nested calls use the innermost arguments first.
use std::collections::HashMap;

use lintpile_core::Span;
use roxmltree::Node;

use super::super::{split_semicolon_list, GraphNodeInfo};
use super::{property_key, Properties, Scope, MAX_EXPANDED};

const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(super) struct Macros<'a, 'input> {
    definitions: HashMap<&'a str, Option<Node<'a, 'input>>>,
    replayed: usize,
    facts: usize,
}

impl<'a, 'input> Macros<'a, 'input> {
    pub(super) fn declare(&mut self, elem: Node<'a, 'input>, root: Node<'a, 'input>) {
        if let Some(name) = elem.attribute("Name") {
            let local = elem.has_tag_name("Macro") && elem.parent() == Some(root);
            self.definitions
                .entry(name)
                .and_modify(|entry| *entry = None)
                .or_insert(local.then_some(elem));
        }
    }

    // rule-source: unreal/buildgraph-incomplete-expansion validate
    pub(super) fn invoke(
        &mut self,
        call: Node<'_, '_>,
        caller: &mut Properties,
    ) -> Option<Vec<GraphNodeInfo>> {
        if call.range().start < caller.uncertain_until {
            return None;
        }
        self.expand(call, caller, &mut Vec::new())
    }

    fn expand(
        &mut self,
        call: Node<'_, '_>,
        caller: &mut Properties,
        trace: &mut Vec<Span>,
    ) -> Option<Vec<GraphNodeInfo>> {
        if trace.len() >= MAX_DEPTH || call.has_children() {
            return None;
        }
        let name = caller.expand(call.attribute("Name")?)?;
        let definition = self.definitions.get(name.as_str()).copied().flatten()?;
        // Include repeated literal bytes, not just interpolated bytes, in the
        // budget. A tiny call can replay a large declaration many times.
        self.replayed = self.replayed.checked_add(definition.range().len())?;
        if self.replayed > MAX_EXPANDED {
            return None;
        }
        if call.attributes().len() > 64 {
            return None;
        }
        let mut local = Scope::new(definition.range().end);
        for attr in ["Arguments", "OptionalArguments"] {
            let names = definition.attribute(attr).unwrap_or_default();
            for param in names.split(';').filter(|s| !s.is_empty()) {
                let key = property_key(param)?;
                if matches!(param, "Name" | "If") || local.values.contains_key(&key) {
                    return None;
                }
                let value = match call.attribute(param) {
                    Some(raw) => caller.expand(raw)?,
                    None if attr == "OptionalArguments" => String::new(),
                    None => return None,
                };
                local.values.insert(key, Some(value));
            }
        }
        caller.scopes.push(local);
        trace.push(Span::from(call.range()));
        let result = self.instantiate(definition, caller, trace);
        trace.pop();
        caller.scopes.pop();
        result
    }

    fn instantiate(
        &mut self,
        definition: Node<'_, '_>,
        local: &mut Properties,
        trace: &mut Vec<Span>,
    ) -> Option<Vec<GraphNodeInfo>> {
        let mut nodes = Vec::new();
        for elem in definition.children().filter(Node::is_element) {
            if !local.guard(elem)? {
                continue;
            }
            let kind = match elem.tag_name().name() {
                "Expand" => {
                    nodes.extend(self.expand(elem, local, trace)?);
                    continue;
                }
                "Node" => "Node",
                "Aggregate" => "Aggregate",
                _ => return None,
            };
            let name = local.expand(elem.attribute("Name")?)?;
            if name.trim().is_empty() {
                return None;
            }
            let mut node = GraphNodeInfo {
                name: name.trim().to_owned(),
                kind,
                span: trace[0],
                origins: std::iter::once(Span::from(elem.range()))
                    .chain(trace.iter().skip(1).copied())
                    .collect(),
                requires: list(local, elem, "Requires")?,
                produces: list(local, elem, "Produces")?,
            };
            for task in elem.children().filter(Node::is_element) {
                if !local.guard(task)? {
                    continue;
                }
                if task.has_children()
                    || matches!(
                        task.tag_name().name(),
                        "Expand"
                            | "Property"
                            | "StringOp"
                            | "Regex"
                            | "ForEach"
                            | "Switch"
                            | "Do"
                            | "Include"
                            | "Macro"
                            | "Extend"
                            | "EnvVar"
                            | "Node"
                            | "Aggregate"
                    )
                {
                    return None;
                }
                node.produces.extend(list(local, task, "Tag")?);
            }
            // A repeated list can otherwise amplify into a large cross product
            // when many requirements share a tag with many producers.
            self.facts += 1 + node.requires.len() + node.produces.len();
            if self.facts > 2048 {
                return None;
            }
            nodes.push(node);
        }
        Some(nodes)
    }
}

fn list(local: &mut Properties, elem: Node<'_, '_>, attr: &str) -> Option<Vec<String>> {
    let raw = elem.attribute(attr).unwrap_or_default();
    Some(
        split_semicolon_list(&local.expand(raw)?)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}
