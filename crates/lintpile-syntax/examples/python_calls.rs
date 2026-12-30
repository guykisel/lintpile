//! Both callers assume an independently established, ordinary function target.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Span;
use lintpile_syntax::{
    python_calls::{Mismatch, Signature, Supply},
    script::{top_level_calls, ScriptCall},
};

/// Report a proven mismatch only. A spread is not evidence of a missing value.
pub fn incompatible(signature: &Signature, call: &ScriptCall<'_>) -> Option<Mismatch> {
    signature.bind(call)?.err()
}

/// A traversal rule can ask where an omitted option got its default. The
/// caller still has to prove that the traversal must preserve this option.
pub fn reset(signature: &Signature, call: &ScriptCall<'_>, option: &str) -> Option<Span> {
    match signature.bind(call)?.ok()?.get(option)? {
        Supply::Default(site) => Some(*site),
        Supply::Explicit(_) => None,
    }
}

pub fn main() -> Result<(), &'static str> {
    let source = "def select(tree, *, include_editor=False): pass\nselect(child, editor=True)\nselect(child)\nselect(child, include_editor=False)";
    let tree = SupportLang::Python.ast_grep(source);
    let root = tree.root();
    let signature = Signature::from_function(&root.child(0).ok_or("missing declaration")?)
        .ok_or("unknown signature")?;
    let mut calls = top_level_calls(&root).ok_or("invalid module")?;
    assert!(matches!(
        incompatible(&signature, &calls.next().ok_or("missing call")?),
        Some(Mismatch::UnexpectedKeyword(_))
    ));
    let site = reset(
        &signature,
        &calls.next().ok_or("missing call")?,
        "include_editor",
    )
    .ok_or("expected default")?;
    assert_eq!(&source[site.start..site.end], "False");
    assert_eq!(
        reset(
            &signature,
            &calls.next().ok_or("missing call")?,
            "include_editor"
        ),
        None
    );
    Ok(())
}
