use super::{Report, Rule};
use lintpile_core::{Diagnostic, FileContext, FileMetadata, FilesLinterConfig, RuleMetadata};

type Declaration = Rule<MetadataCheck>;
type MetadataCheck = fn(&FileMetadata, &FilesLinterConfig, Report) -> Option<Diagnostic>;

include!(concat!(env!("OUT_DIR"), "/native-metadata.rs"));

pub(crate) fn rules() -> impl Iterator<Item = RuleMetadata> {
    RULES.iter().map(Rule::metadata)
}

pub(crate) fn check(ctx: &FileContext, cfg: &FilesLinterConfig, out: &mut Vec<Diagnostic>) {
    out.extend(
        RULES
            .iter()
            .filter_map(|rule| (rule.check)(&ctx.metadata, cfg, rule.report(ctx))),
    );
}
