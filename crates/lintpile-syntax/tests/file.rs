//! A context supplies only its own, unchanged source to a parser.
use ast_grep_language::SupportLang;
use lintpile_core::{syntax::FileParser, FileContext};
use lintpile_syntax::{node_has_error, FileGrammar};
use std::{
    borrow::Cow,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Barrier,
    },
};

fn file(text: &str) -> FileContext {
    FileContext::from_bytes(
        "scene.py".into(),
        "scene.py".into(),
        text.as_bytes().to_vec(),
    )
}

#[test]
fn reuse_requires_the_same_source_grammar_and_snapshot() {
    let mut ctx = file("print('π')\r\n");
    let python = FileGrammar(SupportLang::Python);
    let js = FileGrammar(SupportLang::JavaScript);
    {
        let original = ctx.parse(python).unwrap();
        let other = ctx.parse(js).unwrap();
        assert_eq!(*other.lang(), SupportLang::JavaScript);
        assert!(matches!(other, Cow::Owned(_)));
        let repeated = ctx.parse(python).unwrap();
        assert!(std::ptr::eq(original.as_ref(), repeated.as_ref()));
        let copy = ctx.clone();
        let independent = copy.parse(python).unwrap();
        assert!(!std::ptr::eq(original.as_ref(), independent.as_ref()));
    }
    // Even callers replacing the public text in place cannot reuse stale nodes.
    ctx.text = Some("print('π' \r\n".into());
    let changed = ctx.parse(python).unwrap();
    assert_eq!(changed.source(), "print('π' \r\n");
    assert!(node_has_error(&changed.root()));
    ctx.text = None;
    assert!(ctx.parse(python).is_none());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Literal,
    Folded,
}
static PARSES: AtomicUsize = AtomicUsize::new(0);

impl FileParser for Mode {
    type Tree = (String, String);
    fn parse(self, text: &str) -> Self::Tree {
        PARSES.fetch_add(1, Ordering::Relaxed);
        let name = match self {
            Self::Literal => text.to_owned(),
            Self::Folded => text.to_ascii_lowercase(),
        };
        (text.to_owned(), name)
    }
    fn source(tree: &Self::Tree) -> &str {
        &tree.0
    }
}

#[test]
fn one_concurrent_initialization_and_independent_option_fallback() {
    let ctx = file("Actor");
    let start = Barrier::new(4);
    assert_eq!(PARSES.load(Ordering::Relaxed), 0);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                start.wait();
                let tree = ctx.parse(Mode::Literal).unwrap();
                assert_eq!(tree.1, "Actor");
            });
        }
    });
    assert_eq!(PARSES.load(Ordering::Relaxed), 1);
    assert_eq!(ctx.parse(Mode::Folded).unwrap().1, "actor");
    assert_eq!(ctx.parse(Mode::Literal).unwrap().1, "Actor");
    assert_eq!(PARSES.load(Ordering::Relaxed), 2);
    let tree = ctx.parse(FileGrammar(SupportLang::Python)).unwrap();
    assert_eq!(tree.source(), "Actor");
}
