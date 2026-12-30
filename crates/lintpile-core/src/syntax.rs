//! One optional syntax tree per file snapshot. No parser dependency in core.
use crate::FileContext;
use std::{any::Any, borrow::Cow, sync::OnceLock};

/// A parser value identifies the grammar and **all** parse options. Parsing
/// must be deterministic over that value and the whole, unchanged source.
/// Include recovered trees; individual consumers decide whether to use them.
pub trait FileParser: Copy + Eq + Send + Sync + 'static {
    type Tree: Clone + Send + Sync + 'static;
    fn parse(self, text: &str) -> Self::Tree;
    /// The exact input retained by the tree, not a reconstructed rendering.
    fn source(tree: &Self::Tree) -> &str;
}

#[derive(Debug, Default)]
pub(crate) struct Slot(OnceLock<Box<dyn Any + Send + Sync>>);

// Cloning a context starts a separate snapshot, not a second tree owner.
impl Clone for Slot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl FileContext {
    /// Borrow the first parse when the parser, options and text agree.
    /// Incompatible requests parse separately and never evict that tree.
    /// Use a new context for new bytes. No tree for absent text.
    pub fn parse<P: FileParser>(&self, parser: P) -> Option<Cow<'_, P::Tree>> {
        let text = self.text()?;
        let first = self
            .syntax
            .0
            .get_or_init(|| Box::new((parser, parser.parse(text))));
        if let Some((original, tree)) = first.downcast_ref::<(P, P::Tree)>()
            && *original == parser
            && P::source(tree) == text
        {
            return Some(Cow::Borrowed(tree));
        }
        Some(Cow::Owned(parser.parse(text)))
    }
}
