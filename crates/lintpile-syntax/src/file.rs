use ast_grep_core::{tree_sitter::StrDoc, AstGrep};
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::syntax::FileParser;

/// The default ast-grep grammar over a complete file. No projection,
/// preprocessing, path inference or consumer-specific recovery policy.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileGrammar(pub SupportLang);

impl FileParser for FileGrammar {
    type Tree = AstGrep<StrDoc<SupportLang>>;

    fn parse(self, text: &str) -> Self::Tree {
        let lang = self.0;
        let _parse = tracing::info_span!("lintpile::ast_parse", lang = %lang).entered();
        lang.ast_grep(text)
    }

    fn source(tree: &Self::Tree) -> &str {
        tree.source()
    }
}
