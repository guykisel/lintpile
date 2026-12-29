//! Three probes for a controlled C# fixture, not policy or a general matcher.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::{
    csharp_reads::{argument, MethodReads, Pair},
    SyntaxNode,
};

pub const MATRIX: &str = include_str!("reads.cs.inc");

fn call<'a>(method: &SyntaxNode<'a>, name: &str) -> Option<SyntaxNode<'a>> {
    method.dfs().find(|n| {
        n.kind() == "invocation_expression" && n.field("function").is_some_and(|f| f.text() == name)
    })
}

/// Applies equally to an assertion and an ordinary content comparison.
pub fn comparison(
    reads: &MethodReads<'_>,
    method: &SyntaxNode<'_>,
    function: &str,
) -> Option<Pair> {
    let args = call(method, function)?.field("arguments")?;
    reads.compare(&argument(&args, 0)?, &argument(&args, 1)?)
}

/// One guard and one indexer in each fixture method. Inspect each pair independently.
pub fn lookup(reads: &MethodReads<'_>, method: &SyntaxNode<'_>) -> Option<(Pair, Pair)> {
    let guard = call(method, "d.ContainsKey")?;
    let index = method
        .dfs()
        .find(|n| n.kind() == "element_access_expression")?;
    let receiver = reads.compare(
        &guard.field("function")?.field("expression")?,
        &index.field("expression")?,
    )?;
    let key = reads.compare(
        &argument(&guard.field("arguments")?, 0)?,
        &argument(&index.field("subscript")?, 0)?,
    )?;
    Some((receiver, key))
}

pub fn main() {
    let tree = SupportLang::CSharp.ast_grep(MATRIX);
    for method in tree
        .root()
        .dfs()
        .filter(|n| n.kind() == "method_declaration")
    {
        let Some(reads) = MethodReads::collect(&method) else {
            continue;
        };
        if let (Some(assertion), Some(comparison), Some((receiver, key))) = (
            comparison(&reads, &method, "Assert.Equal"),
            comparison(&reads, &method, "StringComparer.Ordinal.Equals"),
            lookup(&reads, &method),
        ) {
            println!("{assertion:?} {comparison:?} {receiver:?} {key:?}");
        }
    }
}
