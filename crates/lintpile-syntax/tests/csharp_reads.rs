#[path = "../examples/repeated_reads.rs"]
mod probes;
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Span;
use lintpile_syntax::{
    csharp_reads::{
        argument, Consumption,
        Evidence::{DifferentSyntax, Parameter, SameLiteral, Unresolved},
        MethodReads, Pair,
    },
    SyntaxNode,
};
use probes::{comparison, lookup, MATRIX};

fn text(span: Span) -> &'static str {
    &MATRIX[span.start..span.end]
}

fn check_pair(pair: Pair, expected: &str, between: &str) {
    assert_eq!(text(pair.first.span), expected);
    assert_eq!(text(pair.second.span), expected);
    assert_eq!(
        &MATRIX[pair.first.span.end..pair.second.span.start],
        between
    );
    for operand in [pair.first, pair.second] {
        match expected {
            "q.Dequeue()" => assert_eq!(operand.consumption, Some(Consumption::Direct)),
            "Wrap(q.Dequeue())" => {
                let site = Span::new(operand.span.start + "Wrap(".len(), operand.span.end - 1);
                assert_eq!(text(site), "q.Dequeue()");
                assert_eq!(operand.consumption, Some(Consumption::Nested(site)));
            }
            _ => assert_eq!(operand.consumption, None),
        }
    }
}

#[test]
fn assertion_comparison_and_guard_share_evidence_but_not_policy() {
    probes::main();
    let tree = SupportLang::CSharp.ast_grep(MATRIX);
    let mut names = Vec::new();
    for method in tree
        .root()
        .dfs()
        .filter(|n| n.kind() == "method_declaration")
    {
        let reads = MethodReads::collect(&method).unwrap();
        let Some(assertion) = comparison(&reads, &method, "Assert.Equal") else {
            continue;
        };
        let ordinary = comparison(&reads, &method, "StringComparer.Ordinal.Equals").unwrap();
        let (receiver, key) = lookup(&reads, &method).unwrap();
        let name = method.field("name").unwrap().text().into_owned();
        let expr = match name.as_str() {
            "Consume" => "q.Dequeue()",
            "Nested" => "Wrap(q.Dequeue())",
            "Constant" => "\"oak\"",
            _ => "Key",
        };
        check_pair(assertion, expr, ", ");
        check_pair(ordinary, expr, ", ");
        let write = match name.as_str() {
            "Changed" => "Key = \"elm\"; ",
            "Receiver" => "d = other; ",
            _ => "",
        };
        check_pair(key, expr, &format!(")) {{ {write}return Record(a, b, d["));
        check_pair(
            receiver,
            "d",
            &format!(".ContainsKey({expr})) {{ {write}return Record(a, b, "),
        );
        assert!(
            assertion.first.span.start >= method.range().start
                && assertion.second.span.end < ordinary.first.span.start
                && ordinary.second.span.end < receiver.first.span.start
                && key.second.span.end <= method.range().end
        );
        let Parameter {
            declaration,
            assignment,
            ..
        } = receiver.evidence
        else {
            panic!("receiver {name}")
        };
        assert_eq!(text(declaration), "d");
        assert_eq!(assignment.map(text), (name == "Receiver").then_some("d"));
        assert_eq!(ordinary.evidence, assertion.evidence);
        match name.as_str() {
            "Constant" => assert_eq!(key.evidence, SameLiteral),
            "Getter" | "Local" | "Consume" | "Nested" => assert_eq!(key.evidence, Unresolved),
            _ => {
                let Parameter {
                    declaration,
                    written_type,
                    assignment,
                } = key.evidence
                else {
                    panic!("key {name}")
                };
                assert_eq!(text(declaration), "Key");
                assert_eq!(
                    text(written_type),
                    if name == "Converted" {
                        "Symbol"
                    } else {
                        "string"
                    }
                );
                assert_eq!(assignment.map(text), (name == "Changed").then_some("Key"));
                assert_eq!(
                    assertion.evidence,
                    Parameter {
                        declaration,
                        written_type,
                        assignment: None
                    }
                );
            }
        }
        if name != "Changed" {
            assert_eq!(key.evidence, assertion.evidence);
        }
        names.push(name);
    }
    assert_eq!(
        names,
        [
            "Parameter",
            "Getter",
            "Local",
            "Converted",
            "Changed",
            "Receiver",
            "Consume",
            "Nested",
            "Constant"
        ]
    );
}

fn method<'a>(root: &SyntaxNode<'a>) -> Option<SyntaxNode<'a>> {
    root.dfs().find(|n| n.kind() == "method_declaration")
}

#[test]
fn reject_foreign_reversed_and_recovered_inputs() {
    let lang = SupportLang::CSharp;
    let source = "class C { void M(string k){ Assert.Equal(k, k); } }";
    let tree = lang.ast_grep(source);
    let other = lang.ast_grep(source);
    let m = method(&tree.root()).unwrap();
    let reads = MethodReads::collect(&m).unwrap();
    let uses: Vec<_> = m
        .dfs()
        .filter(|n| n.kind() == "identifier" && n.text() == "k")
        .collect();
    assert!(reads.compare(&uses[2], &uses[1]).is_none());
    assert!(reads.compare(&uses[1], &uses[1]).is_none());
    assert!(comparison(&reads, &method(&other.root()).unwrap(), "Assert.Equal").is_none());
    let broken = lang.ast_grep("class C { void M(string k){ Assert.Equal(k, k); }");
    assert!(MethodReads::collect(&method(&broken.root()).unwrap()).is_none());
}

#[test]
fn unsupported_bindings_and_effects_are_not_stability_evidence() {
    for (param, prior) in [
        ("ref string k", ""),
        ("string k", "Change(ref k);"),
        ("string k", "@k = Next();"),
        ("string k", "Action f = () => { k = Next(); }; f();"),
        ("string k", "while (Ready()) { k = Next(); }"),
    ] {
        let source = format!("class C {{ void M({param}) {{ {prior} Assert.Equal(k,k); }} }}");
        let tree = SupportLang::CSharp.ast_grep(&source);
        let m = method(&tree.root()).unwrap();
        let reads = MethodReads::collect(&m).unwrap();
        assert_eq!(
            comparison(&reads, &m, "Assert.Equal").unwrap().evidence,
            Unresolved,
            "{prior}"
        );
    }
    let tree =
        SupportLang::CSharp.ast_grep("class C { void M(){ Assert.Equal(s.Pop(), s.Pop(1)); } }");
    let m = method(&tree.root()).unwrap();
    let pair = comparison(&MethodReads::collect(&m).unwrap(), &m, "Assert.Equal").unwrap();
    assert_eq!(pair.evidence, DifferentSyntax);
    assert_eq!(pair.first.consumption, Some(Consumption::Direct));
    assert_eq!(pair.second.consumption, None);
}

#[test]
fn never_substitute_a_label_modifier_or_later_argument() {
    for first in ["name: k", "ref k", "out k", "in k"] {
        let source = format!("class C {{ void M(string k) {{ F({first}, /* next */ k); }} }}");
        let tree = SupportLang::CSharp.ast_grep(&source);
        let args = tree
            .root()
            .dfs()
            .find(|n| n.kind() == "argument_list")
            .unwrap();
        assert!(argument(&args, 0).is_none());
        assert_eq!(argument(&args, 1).unwrap().text(), "k");
        assert!(argument(&args, 2).is_none());
    }
}
