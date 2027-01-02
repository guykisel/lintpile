use super::{Report, Rule};
use camino::Utf8Path;
use lintpile_core::{
    Diagnostic, FileContext, FileInput, FilesLinterConfig, LintpileConfig, RuleMetadata,
};
use lintpile_unreal_inputs::localization::{is_localization_path, is_utf16_unreal_localization};

type Declaration = Rule<EncodingCheck>;
struct EncodingCheck {
    enabled: fn(&FilesLinterConfig) -> bool,
    evaluate: fn(Encoding, Report) -> Option<Diagnostic>,
}

#[derive(Clone, Copy)]
struct Encoding<'a> {
    bytes: &'a [u8],
    decoded: bool,
}

include!(concat!(env!("OUT_DIR"), "/native-encoding.rs"));

pub(crate) fn rules() -> impl Iterator<Item = RuleMetadata> {
    RULES.iter().map(Rule::metadata)
}

fn selected(config: &LintpileConfig) -> impl Iterator<Item = &'static Rule<EncodingCheck>> + '_ {
    RULES
        .iter()
        .filter(|rule| (rule.check.enabled)(&config.linters.files))
}

// Ordinary source has a stronger text requirement. Other non-binary inputs
// can be checked opportunistically; only localization requires bytes even
// when classified as binary. A missing input is counted by the engine.
pub(crate) fn required_input(path: &Utf8Path, config: &LintpileConfig) -> FileInput {
    if config.linters.files.enabled
        && is_localization_path(path)
        && selected(config).any(|rule| config.effective_severity(rule.id, rule.severity).is_some())
    {
        FileInput::Bytes
    } else {
        FileInput::Metadata
    }
}

pub(crate) fn check(ctx: &FileContext, config: &LintpileConfig, out: &mut Vec<Diagnostic>) {
    check_with(ctx, config, || is_utf16_unreal_localization(ctx), out);
}

fn check_with(
    ctx: &FileContext,
    config: &LintpileConfig,
    recognize: impl FnOnce() -> bool,
    out: &mut Vec<Diagnostic>,
) {
    if ctx.bytes.is_empty()
        || (ctx.is_binary && required_input(&ctx.rel_path, config) != FileInput::Bytes)
    {
        return;
    }
    let input = Encoding {
        bytes: &ctx.bytes,
        decoded: ctx.text().is_some(),
    };
    // Recognize the envelope once per pass. Explicit overrides are per rule;
    // the engine still applies severity and suppression to raw findings.
    let localization = std::cell::LazyCell::new(recognize);
    out.extend(
        selected(config)
            .filter(|rule| config.rules.contains_key(rule.id) || !*localization)
            .filter_map(|rule| (rule.check.evaluate)(input, rule.report(ctx))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RULE_NO_BOM, RULE_UTF8_ENCODING};
    use lintpile_core::RuleSeverityOverride;

    #[test]
    fn only_checks_without_id_overrides_share_the_localization_probe() {
        // Keep the binary eligibility gate out of this demand test.
        let path = Utf8Path::new("input.txt");
        let ctx = FileContext::from_bytes(path.into(), path.into(), vec![0xff, 0xfe]);
        assert!(!ctx.is_binary);
        let run = |config: &LintpileConfig, exempt| {
            let mut calls = 0;
            let mut out = Vec::new();
            check_with(
                &ctx,
                config,
                || {
                    calls += 1;
                    exempt
                },
                &mut out,
            );
            (
                calls,
                out.into_iter().map(|d| d.rule_id).collect::<Vec<_>>(),
            )
        };
        let both = vec![RULE_NO_BOM.to_owned(), RULE_UTF8_ENCODING.to_owned()];
        let mut config = LintpileConfig::default();
        assert_eq!(run(&config, false), (1, both.clone()));
        assert_eq!(run(&config, true), (1, vec![]));
        config
            .rules
            .insert(RULE_NO_BOM.into(), RuleSeverityOverride::Warning);
        assert_eq!(run(&config, true), (1, vec![RULE_NO_BOM.to_owned()]));
        config
            .rules
            .insert(RULE_UTF8_ENCODING.into(), RuleSeverityOverride::Error);
        assert_eq!(run(&config, true), (0, both));
        config.rules.clear();
        config.linters.files.forbid_bom = false;
        config.linters.files.check_utf8 = false;
        assert_eq!(run(&config, false), (0, vec![]));
    }
}
