//! File-local text rules. Filenames set execution order; input types limit
//! which checks can request additional syntax work.
use super::{Report, Rule};
use lintpile_core::{
    Diagnostic, FileContext, FilesLinterConfig, LineEndingStyle, RuleMetadata, Span,
};

type Declaration = Rule<TextCheck>;

struct TextCheck {
    enabled: fn(&FilesLinterConfig) -> bool,
    evaluate: Evaluate,
}

type ExampleCheck =
    for<'a> fn(&FileContext, &'a dyn Fn() -> &'a [Span], &Report, &mut Vec<Diagnostic>);

enum Evaluate {
    Text(fn(&FileContext, &Report, &mut Vec<Diagnostic>)),
    Newlines(fn(&FileContext, LineEndingStyle, &Report, &mut Vec<Diagnostic>)),
    Examples(ExampleCheck),
}

include!(concat!(env!("OUT_DIR"), "/native-text.rs"));

pub(crate) fn rules() -> impl Iterator<Item = RuleMetadata> {
    RULES.iter().map(Rule::metadata)
}

pub(crate) fn check(
    ctx: &FileContext,
    cfg: &FilesLinterConfig,
    parse: impl FnOnce() -> Vec<Span>,
    out: &mut Vec<Diagnostic>,
) {
    if ctx.is_binary || ctx.text().is_none() || ctx.has_raw_pixels() {
        return;
    }
    let examples = std::cell::LazyCell::new(parse);
    for rule in RULES.iter().filter(|rule| (rule.check.enabled)(cfg)) {
        let report = rule.report(ctx);
        match rule.check.evaluate {
            Evaluate::Text(run) => run(ctx, &report, out),
            Evaluate::Newlines(run) => run(ctx, cfg.line_ending, &report, out),
            Evaluate::Examples(run) => run(ctx, &|| &examples, &report, out),
        }
    }
}
