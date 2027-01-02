//! Evaluate conditions once in document order. Inner tag scans must see the
//! same property snapshot as the node/edge scan, not the final assignments.
mod macros;

use std::collections::{HashMap, HashSet};

use roxmltree::{Node, NodeId};

use super::{condition, GraphNodeInfo};
use lintpile_core::Span;

#[derive(Default)]
pub(super) struct Activation {
    disabled: HashSet<NodeId>,
    pub(super) calls: HashMap<NodeId, Vec<GraphNodeInfo>>,
    pub(super) gap: Option<Span>,
}

fn is_switch_arm(elem: Node<'_, '_>) -> bool {
    matches!(elem.tag_name().name(), "Case" | "Default")
        && elem
            .parent_element()
            .is_some_and(|p| p.has_tag_name("Switch"))
}

impl Activation {
    pub(super) fn read(root: Node<'_, '_>) -> Self {
        let mut result = Self::default();
        let mut macros = macros::Macros::default();
        let mut properties = Properties::new(root.range().end);
        let mut skip_until = 0;
        for elem in root.descendants().filter(Node::is_element) {
            if elem.range().start < skip_until {
                continue;
            }
            properties.advance(elem.range().start);
            // Direct arms were already evaluated at entry to their switch.
            if is_switch_arm(elem) {
                if result.disabled.contains(&elem.id()) {
                    skip_until = elem.range().end;
                }
                continue;
            }
            if matches!(elem.tag_name().name(), "Macro" | "Extend") {
                macros.declare(elem, root);
                result.disabled.insert(elem.id());
                skip_until = elem.range().end;
                continue;
            }
            let active = properties.guard(elem);
            if active == Some(false) {
                result.disabled.insert(elem.id());
                skip_until = elem.range().end;
                continue;
            }
            if active.is_none() {
                properties.defer(elem);
            }
            if elem.has_tag_name("Switch") {
                result.select_arms(elem, &mut properties);
            } else if elem.has_tag_name("Expand") {
                result.expand(elem, &mut macros, &mut properties);
                skip_until = elem.range().end;
            } else if elem != root {
                properties.observe(elem);
            }
        }
        result
    }

    fn expand(
        &mut self,
        elem: Node<'_, '_>,
        macros: &mut macros::Macros<'_, '_>,
        properties: &mut Properties,
    ) {
        if let Some(nodes) = macros.invoke(elem, properties) {
            self.calls.insert(elem.id(), nodes);
        } else {
            self.gap.get_or_insert_with(|| Span::from(elem.range()));
            properties.invalidate();
        }
    }

    // A later guard is reached only when earlier bodies did not run. Read
    // all reachable guards before a possible write can invalidate a binding.
    fn select_arms(&mut self, switch: Node<'_, '_>, properties: &mut Properties) {
        let mut matched = false;
        for arm in switch.children().filter(Node::is_element) {
            if !matches!(arm.tag_name().name(), "Case" | "Default") {
                continue;
            }
            if matched {
                self.disabled.insert(arm.id());
            } else if arm.has_tag_name("Default") {
                matched = true;
            } else {
                match properties.guard(arm) {
                    Some(false) => {
                        self.disabled.insert(arm.id());
                    }
                    Some(true) => matched = true,
                    // Neither this body nor a later one is a definite write.
                    None => properties.defer(switch),
                }
            }
        }
    }

    pub(super) fn elements<'a, 'input: 'a>(
        &'a self,
        root: Node<'a, 'input>,
    ) -> impl Iterator<Item = Node<'a, 'input>> {
        let mut skip_until = 0;
        root.descendants()
            .filter(Node::is_element)
            .filter(move |elem| {
                if elem.range().start < skip_until {
                    return false;
                }
                if self.disabled.contains(&elem.id()) {
                    skip_until = elem.range().end;
                    return false;
                }
                if elem.has_tag_name("Expand") {
                    skip_until = elem.range().end;
                }
                true
            })
    }
}

// Bound both a single substitution chain and total amplification per document.
const MAX_VALUE: usize = 4096;
const MAX_EXPANDED: usize = 1024 * 1024;

struct Scope {
    end: usize,
    // An unknown value can still have a known owner on a later assignment.
    values: HashMap<String, Option<String>>,
}

impl Scope {
    fn new(end: usize) -> Self {
        Self {
            end,
            values: HashMap::new(),
        }
    }
}

struct Properties {
    scopes: Vec<Scope>,
    uncertain_until: usize,
    expanded: usize,
}

impl Properties {
    fn new(end: usize) -> Self {
        Self {
            scopes: vec![Scope::new(end)],
            uncertain_until: 0,
            expanded: 0,
        }
    }

    // Leave local scopes before evaluating the next sibling's own guard.
    fn advance(&mut self, start: usize) {
        while self.scopes.last().is_some_and(|scope| start >= scope.end) {
            self.scopes.pop();
        }
    }

    fn defer(&mut self, elem: Node<'_, '_>) {
        self.uncertain_until = self.uncertain_until.max(elem.range().end);
    }

    fn guard(&mut self, elem: Node<'_, '_>) -> Option<bool> {
        elem.attribute("If").map_or(Some(true), |text| {
            if text.contains("$(") {
                condition::evaluate(&self.expand(text)?)
            } else {
                condition::evaluate(text)
            }
        })
    }

    fn observe(&mut self, elem: Node<'_, '_>) {
        match elem.tag_name().name() {
            "Property" => self.assign(elem),
            "Agent" if self.scopes.len() == 1 => self.scopes.push(Scope::new(elem.range().end)),
            "Node" if self.scopes.len() == 2 => self.scopes.push(Scope::new(elem.range().end)),
            "Do" => {} // A block shares the enclosing scope.
            "Include" | "ForEach" | "Option" | "EnvVar" | "Regex" | "StringOp" => {
                self.invalidate();
                self.defer(elem);
            }
            _ => self.defer(elem),
        }
    }

    fn invalidate(&mut self) {
        for scope in &mut self.scopes {
            scope.values = HashMap::new();
        }
    }

    fn assign(&mut self, elem: Node<'_, '_>) {
        let Some(key) = elem.attribute("Name").and_then(property_key) else {
            self.invalidate();
            return;
        };
        let owner = self
            .scopes
            .iter()
            .position(|scope| scope.values.contains_key(&key));
        let parent = elem
            .attribute("CreateInParentScope")
            .map_or(Some(false), |flag| {
                condition::boolean(self.expand(flag)?.trim())
            });
        // Writes update the existing owner. Only definite introductions can
        // create a binding. Don't infer a value for conflicting parent requests.
        let target = match (owner, parent) {
            (Some(index), Some(false)) => index,
            (Some(index), _) => {
                self.scopes[index].values.insert(key, None);
                return;
            }
            (None, Some(in_parent)) if elem.range().start >= self.uncertain_until => {
                let Some(index) = self.scopes.len().checked_sub(1 + usize::from(in_parent)) else {
                    return;
                };
                index
            }
            _ => return,
        };
        let value = if elem.range().start >= self.uncertain_until && !elem.has_children() {
            elem.attribute("Value").and_then(|v| self.expand(v))
        } else {
            None
        };
        self.scopes[target].values.insert(key, value);
    }

    fn expand(&mut self, mut text: &str) -> Option<String> {
        if text.len() > MAX_VALUE {
            return None;
        }
        let mut output = String::new();
        while let Some((prefix, reference)) = text.split_once("$(") {
            let (name, tail) = reference.split_once(')')?;
            let key = property_key(name)?;
            let value = self
                .scopes
                .iter()
                .rev()
                .find_map(|scope| scope.values.get(&key))?
                .as_ref()?;
            self.expanded += value.len();
            if self.expanded > MAX_EXPANDED || output.len() + prefix.len() + value.len() > MAX_VALUE
            {
                return None;
            }
            output.push_str(prefix);
            output.push_str(value);
            text = tail;
        }
        output.push_str(text);
        (output.len() <= MAX_VALUE && !output.contains("$(")).then_some(output)
    }
}

fn property_key(name: &str) -> Option<String> {
    (!name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        .then(|| name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutions_stop_at_both_limits_and_decline_unresolved_names() {
        let mut properties = Properties::new(1);
        properties.scopes[0]
            .values
            .insert("x".into(), Some("a".repeat(MAX_VALUE)));
        assert_eq!(properties.expand("$(X)").unwrap().len(), MAX_VALUE);
        for input in ["$(X)x", "x$(X)", "$(X)$(X)", "$(X", "$(Y)", "$(X$(X))"] {
            assert_eq!(properties.expand(input), None);
        }
        properties.expanded = MAX_EXPANDED - MAX_VALUE;
        assert!(properties.expand("$(X)").is_some());
        assert!(properties.expand("$(X)").is_none());
    }
}
