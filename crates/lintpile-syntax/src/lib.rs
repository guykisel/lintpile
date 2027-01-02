//! Syntax evidence over borrowed ast-grep trees. No rule packs or diagnostic policy.
//! Enable `yaml` for the grammar-scoped matcher library.
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::SupportLang;

pub mod cpp_flow;
pub mod cpp_receivers;
pub mod cpp_targets;
pub mod csharp_api;
pub mod csharp_reads;
pub mod csharp_slots;
mod file;
pub mod language;
pub use file::FileGrammar;
pub mod output;
pub mod python_bindings;
pub mod python_calls;
pub mod python_output;
pub mod rust_calls;
pub mod rust_command;
pub mod rust_decisions;
pub mod rust_flow;
pub mod rust_output;
pub mod script;
pub mod selected_path;
#[cfg(feature = "yaml")]
pub mod utilities;

/// An ast-grep node backed by the original UTF-8 input.
pub type SyntaxNode<'tree> = Node<'tree, StrDoc<SupportLang>>;

/// Include missing tokens as well as explicit error nodes in the subtree.
pub fn node_has_error(node: &SyntaxNode<'_>) -> bool {
    node.dfs()
        .any(|child| child.is_error() || child.is_missing())
}
