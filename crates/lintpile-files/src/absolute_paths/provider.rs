//! Optional syntax evidence without linking a parser into the standalone files pack.
use crate::FilesLinter;
use lintpile_core::{
    Diagnostic, FileContext, Linter, LintpileConfig, RuleMetadata, Span, WorkspaceContext,
};

type PathExamples = fn(&FileContext, &LintpileConfig) -> Option<Vec<Span>>;

impl FilesLinter {
    /// Supply sorted, non-overlapping path example byte spans from the host parser.
    /// The key must distinguish the parser from other providers in the same host.
    pub fn with_path_examples(self, cache_key: &'static str, parser: PathExamples) -> impl Linter {
        WithPathExamples { cache_key, parser }
    }
}

struct WithPathExamples {
    cache_key: &'static str,
    parser: PathExamples,
}

impl Linter for WithPathExamples {
    fn name(&self) -> &str {
        FilesLinter.name()
    }
    fn cache_key(&self) -> &str {
        self.cache_key
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        FilesLinter.rules()
    }
    fn check_replaced_symlink(
        &self,
        path: &camino::Utf8Path,
        config: &LintpileConfig,
    ) -> Option<Diagnostic> {
        FilesLinter.check_replaced_symlink(path, config)
    }

    fn git_text_rule(&self, config: &LintpileConfig) -> Option<lintpile_core::rule::GitTextRule> {
        FilesLinter.git_text_rule(config)
    }
    fn git_attribute_rules(
        &self,
        config: &LintpileConfig,
    ) -> lintpile_core::rule::GitAttributeRules {
        FilesLinter.git_attribute_rules(config)
    }

    fn expects_source(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        FilesLinter.expects_source(path, config)
    }
    fn file_input(
        &self,
        path: &camino::Utf8Path,
        config: &LintpileConfig,
    ) -> lintpile_core::FileInput {
        FilesLinter.file_input(path, config)
    }
    fn check_workspace(&self, ctx: &WorkspaceContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        FilesLinter.check_workspace(ctx, config)
    }
    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        FilesLinter::check_with_path_examples(ctx, config, || {
            (self.parser)(ctx, config).unwrap_or_default()
        })
    }
}
