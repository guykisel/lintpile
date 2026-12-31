//! Evaluate conditions once in document order. Inner tag scans must see the
//! same property snapshot as the node/edge scan, not the final assignments.
use std::collections::{HashMap, HashSet};

use roxmltree::{Node, NodeId};

use super::condition;

#[derive(Default)]
pub(super) struct Activation {
    disabled: HashSet<NodeId>,
}

impl Activation {
    pub(super) fn read(root: Node<'_, '_>) -> Self {
        let mut result = Self::default();
        let mut properties = Properties::default();
        let mut skip_until = 0;
        for elem in root.descendants().filter(Node::is_element) {
            if elem.range().start < skip_until {
                continue;
            }
            // Direct arms were already evaluated at entry to their switch.
            if matches!(elem.tag_name().name(), "Case" | "Default")
                && elem
                    .parent_element()
                    .is_some_and(|p| p.has_tag_name("Switch"))
            {
                if result.disabled.contains(&elem.id()) {
                    skip_until = elem.range().end;
                }
                continue;
            }
            let active = properties.guard(elem);
            if active == Some(false) {
                result.disabled.insert(elem.id());
                skip_until = elem.range().end;
            } else if elem.has_tag_name("Switch") {
                result.select_arms(elem, &mut properties);
            } else {
                properties.observe(elem, active == Some(true) && elem.parent() == Some(root));
            }
        }
        result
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
                    None => {} // Either this arm or a later arm could run.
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
                true
            })
    }
}

// Bound both a single substitution chain and total amplification per document.
const MAX_VALUE: usize = 4096;
const MAX_EXPANDED: usize = 1024 * 1024;

#[derive(Default)]
struct Properties {
    known: HashMap<String, String>,
    expanded: usize,
}

impl Properties {
    fn guard(&mut self, elem: Node<'_, '_>) -> Option<bool> {
        elem.attribute("If").map_or(Some(true), |text| {
            if text.contains("$(") {
                condition::evaluate(&self.expand(text)?)
            } else {
                condition::evaluate(text)
            }
        })
    }

    fn observe(&mut self, elem: Node<'_, '_>, definite_root: bool) {
        match elem.tag_name().name() {
            "Property" => {
                let Some(key) = elem.attribute("Name").and_then(property_key) else {
                    self.known.clear();
                    return;
                };
                if definite_root
                    && !elem.has_children()
                    && !elem.has_attribute("CreateInParentScope")
                    && let Some(value) = elem.attribute("Value").and_then(|v| self.expand(v))
                {
                    self.known.insert(key, value);
                    return;
                }
                // Unknown activation, inner scopes and computed values may
                // overwrite an existing binding. Never reuse a stale value.
                self.known.remove(&key);
            }
            "Include" | "Expand" | "Macro" | "Extend" | "ForEach" | "Option" | "EnvVar"
            | "Regex" | "StringOp" => self.known.clear(),
            _ => {}
        }
    }

    fn expand(&mut self, mut text: &str) -> Option<String> {
        if text.len() > MAX_VALUE {
            return None;
        }
        let mut output = String::new();
        while let Some((prefix, reference)) = text.split_once("$(") {
            let (name, tail) = reference.split_once(')')?;
            let value = self.known.get(&property_key(name)?)?;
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
        let mut properties = Properties::default();
        properties.known.insert("x".into(), "a".repeat(MAX_VALUE));
        assert_eq!(properties.expand("$(X)").unwrap().len(), MAX_VALUE);
        for input in ["$(X)x", "x$(X)", "$(X)$(X)", "$(X", "$(Y)", "$(X$(X))"] {
            assert_eq!(properties.expand(input), None);
        }
        properties.expanded = MAX_EXPANDED - MAX_VALUE;
        assert!(properties.expand("$(X)").is_some());
        assert!(properties.expand("$(X)").is_none());
    }
}
