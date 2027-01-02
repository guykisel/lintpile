//! Offline candidates for sharing small Rust decisions. Compare syntax and
//! repeated names, not types, binding identity, purity or behavior. In
//! particular, do not generate edits from a group.
use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Each key is one caller-supplied file identity, regardless of hit count.
pub type Sites = BTreeMap<String, Vec<Span>>;

#[derive(Default)]
pub struct Decisions {
    files: BTreeSet<String>,
    groups: BTreeMap<Vec<Part>, Sites>,
}

// Compare complete keys. Keep token boundaries, operators, literal spellings,
// field names and qualified paths. Grammar IDs never leave this run.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Open(u16),
    Close,
    Token(u16, String),
    Local(usize),
    Parameter,
}

#[derive(Default)]
struct Pattern {
    parts: Vec<Part>,
    names: BTreeMap<String, usize>,
    calls: usize,
    literal: bool,
    repeated: bool,
}

impl Pattern {
    fn collect(mut self, node: &SyntaxNode<'_>) -> Option<Vec<Part>> {
        if node.range().len() > 2048 {
            return None;
        }
        self.visit(node, None)?;
        (self.parts.len() <= 180 && self.calls >= 2 && self.literal && self.repeated)
            .then_some(self.parts)
    }

    // Only simple single-parameter expression closures. Distinguish a use of
    // the parameter from a capture, including when a receiver is shadowed.
    fn visit(&mut self, node: &SyntaxNode<'_>, parameter: Option<&str>) -> Option<()> {
        if self.parts.len() >= 180 {
            return None;
        }
        let kind = node.kind();
        let mut bound = None;
        match kind.as_ref() {
            "block" | "macro_invocation" | "let_condition" | "match_expression" => return None,
            "closure_expression" => {
                let params = node.field("parameters")?;
                let mut args = params.named_children().filter(|n| !n.is_extra());
                let arg = args.next()?;
                if parameter.is_some() || arg.kind() != "identifier" || args.next().is_some() {
                    return None;
                }
                bound = Some(arg.text());
            }
            "call_expression" => self.calls += 1,
            "string_literal" | "raw_string_literal" | "char_literal" => {
                self.literal = true;
                self.token(node);
                return Some(());
            }
            "identifier" if variable(node) => {
                let name = node.text();
                if Some(name.as_ref()) == parameter {
                    if node.parent()?.kind() != "closure_parameters" {
                        self.repeated = true;
                    }
                    self.parts.push(Part::Parameter);
                } else {
                    let next = self.names.len();
                    let id = *self.names.entry(name.into_owned()).or_insert(next);
                    self.repeated |= id != next;
                    self.parts.push(Part::Local(id));
                }
                return Some(());
            }
            _ => {}
        }
        if node.is_leaf() {
            self.token(node);
        } else {
            self.parts.push(Part::Open(node.kind_id()));
            for child in node.children().filter(|n| !n.is_extra()) {
                self.visit(&child, bound.as_deref().or(parameter))?;
            }
            self.parts.push(Part::Close);
        }
        Some(())
    }

    fn token(&mut self, node: &SyntaxNode<'_>) {
        self.parts
            .push(Part::Token(node.kind_id(), node.text().into_owned()));
    }
}

fn variable(node: &SyntaxNode<'_>) -> bool {
    node.text()
        .starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && node.parent().is_some_and(|p| {
            !matches!(
                p.kind().as_ref(),
                "scoped_identifier"
                    | "scoped_type_identifier"
                    | "call_expression"
                    | "generic_function"
            )
        })
}

impl Decisions {
    /// Accept one complete parse per file. A duplicate or recovered tree is
    /// rejected before contributing any evidence. Omit inline `mod tests`.
    #[must_use]
    pub fn add(&mut self, path: &str, root: &SyntaxNode<'_>) -> bool {
        if root.lang() != &SupportLang::Rust
            || root.kind() != "source_file"
            || root.get_inner_node().has_error()
            || !self.files.insert(path.to_owned())
        {
            return false;
        }
        let mut pending = vec![root.clone()];
        while let Some(node) = pending.pop() {
            match node.kind().as_ref() {
                "mod_item" if node.field("name").is_some_and(|n| n.text() == "tests") => continue,
                "call_expression" | "binary_expression" => {
                    if let Some(key) = Pattern::default().collect(&node) {
                        let range = node.range();
                        self.groups
                            .entry(key)
                            .or_default()
                            .entry(path.to_owned())
                            .or_default()
                            .push(Span::new(range.start, range.end));
                    }
                }
                _ => {}
            }
            pending.extend(node.named_children().filter(|n| !n.is_extra()));
        }
        true
    }

    /// At least two files. Prefer larger expressions over fully nested groups,
    /// but keep a smaller decision when another caller uses it independently.
    pub fn groups(self, minimum_files: usize) -> Vec<Sites> {
        let mut candidates: Vec<_> = self
            .groups
            .into_iter()
            .filter(|(_, sites)| sites.len() >= minimum_files.max(2))
            .collect();
        candidates.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
        let mut kept = Vec::new();
        for (_, mut sites) in candidates {
            if !kept.iter().any(|parent| covered(&sites, parent)) {
                for spans in sites.values_mut() {
                    spans.sort_by_key(|s| s.start);
                }
                kept.push(sites);
            }
        }
        kept.sort_by_key(|sites| std::cmp::Reverse(sites.len()));
        kept
    }
}

fn covered(sites: &Sites, parent: &Sites) -> bool {
    sites.iter().all(|(path, spans)| {
        parent.get(path).is_some_and(|outer| {
            spans
                .iter()
                .all(|s| outer.iter().any(|p| p.start <= s.start && s.end <= p.end))
        })
    })
}
