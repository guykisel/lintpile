//! Opt-in contract for a required, package-only `-PackageListFile` input.
use lintpile_core::{Diagnostic, FileContext, RuleCategory, Severity, SourceSlice, Span};

pub(super) const INVALID: &str = "unreal/required-cook-list";

// A portable producer contract, not the grammar of every commandlet argument.
pub(super) fn component(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

pub(super) fn package(value: &str) -> bool {
    let Some((mount, rest)) = value.strip_prefix('/').and_then(|v| v.split_once('/')) else {
        return false;
    };
    component(mount) && rest.split('/').all(component)
}

// rule-source: unreal/required-cook-list validate
pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    let error = |span, message| {
        super::span_diag(
            ctx,
            INVALID,
            Severity::Error,
            RuleCategory::Correctness,
            message,
            span,
        )
    };
    let mut diagnostics = Vec::new();
    let mut has_rows = false;
    // lintpile-ignore-next-line[project/physical-line-syntax]: Each physical line is one entry; comments end at the newline.
    for line in SourceSlice::new(text).lines() {
        let raw = line.text();
        let row = if line.span().start == 0 {
            raw.strip_prefix('\u{feff}').unwrap_or(raw)
        } else {
            raw
        };
        let value = row.split_once('#').map_or(row, |(entry, _)| entry).trim();
        if value.is_empty() {
            continue;
        }
        has_rows = true;
        if !package(value)
            && let Some(entry) = line.find(value)
        {
            diagnostics.push(error(
                entry.span(),
                "Expected a package like /Game/Maps/Arena. Use a mount and path components with letters, digits, underscores or hyphens.",
            ));
        }
    }
    if !has_rows {
        diagnostics.push(error(
            Span::new(0, 0),
            "This required cook list contributes no entries after removing comments and whitespace. Check the producer before starting a targeted cook.",
        ));
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnrealLinter;
    use lintpile_core::{Linter, LintpileConfig};

    const PATH: &str = "Windows.unreal-required-packages.txt";

    fn scan(path: &str, text: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(path.into(), path.into(), text.as_bytes().to_vec());
        UnrealLinter.check_file(&ctx, &LintpileConfig::default())
    }

    #[test]
    fn only_the_required_list_contract_rejects_no_entries() {
        for text in [
            "",
            "\u{feff}",
            " \n\t\r\n",
            "\u{feff}# summary\r\n  # /Game/One",
        ] {
            let hits = scan(PATH, text);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].rule_id, INVALID);
            assert!(hits[0].message.contains("no entries"));
            for path in [
                "NeverCook.txt",
                "Windows.unreal-required-packages.txt.old",
                "Packages.txt",
            ] {
                assert_eq!(scan(path, text), Vec::new());
            }
        }
    }

    #[test]
    fn mixed_lists_locate_rejected_tokens_in_the_original_bytes() {
        let valid = "\u{feff}/Game/Maps/Crème # test\r\n  /Tools/Part-2/A_1# comment\n";
        assert_eq!(scan(PATH, valid), Vec::new());
        for bad in [
            "/Game",
            "Game/X",
            "/Game/",
            "/Game//A",
            "/Game/../A",
            "/Game/A.A",
            "/Game/Example++",
            "C:\\X",
            "/Game/A.uasset",
            "-Map=A",
            "/Game/A /Game/B",
        ] {
            let text = format!("{valid}  {bad} # ignored\r\n");
            let hits = scan(PATH, &text);
            assert_eq!(hits.len(), 1, "{bad}");
            let span = hits[0].location.span.unwrap();
            assert_eq!(&text[span.start..span.end], bad);
        }
    }
}
