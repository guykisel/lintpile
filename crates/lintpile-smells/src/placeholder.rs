use super::{LINTER_NAME, RULE_AI_PLACEHOLDER_COMMENT};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, Severity, Span,
};

/// Common AI-generated code omission/truncation markers that accidentally get pasted into commits.
const AI_PLACEHOLDER_PHRASES: &[&str] = &[
    "... existing code ...",
    "... rest of code ...",
    "... rest of implementation ...",
    "... rest of file ...",
    "... unchanged ...",
    "... omitted ...",
    "... remaining code ...",
];

// Keep inline trailing comments out of scope. A standalone block can span
// lines, but text following its closing delimiter is never comment content.
pub(super) fn check_comments(
    ctx: &FileContext,
    text: &str,
    comments: &[Span],
    diags: &mut Vec<Diagnostic>,
) {
    for span in comments {
        let before = &text[..span.start];
        if before
            .chars()
            .rev()
            .take_while(|c| *c != '\n')
            .all(char::is_whitespace)
        {
            check_marker(ctx, &text[span.start..span.end], span.start, diags);
        }
    }
}

// No grammar for some script extensions (notably PowerShell and AngelScript).
// Retain the legacy standalone-line heuristic only for unsupported languages.
pub(super) fn fallback_comments(ctx: &FileContext, text: &str, diags: &mut Vec<Diagnostic>) {
    let mut offset = 0;
    // lintpile-ignore-next-line[project/physical-line-syntax]: Compatibility for files without a comment grammar.
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        if ["//", "#", "--", "/*"]
            .iter()
            .any(|prefix| line.trim_start().starts_with(prefix))
        {
            check_marker(ctx, line, offset, diags);
        }
        offset += raw.len();
    }
}

fn check_marker(ctx: &FileContext, line: &str, offset: usize, diags: &mut Vec<Diagnostic>) {
    if !line.contains("...") {
        return;
    }
    let lower = line.to_ascii_lowercase();
    for phrase in AI_PLACEHOLDER_PHRASES {
        if let Some(pos) = lower.find(phrase) {
            let span = Span::new(offset + pos, offset + pos + phrase.len());
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diags.push(
                Diagnostic::new(
                    RULE_AI_PLACEHOLDER_COMMENT,
                    LINTER_NAME,
                    Severity::Error,
                    format!("Possible omission marker `{phrase}` in comment"),
                    loc,
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_context_fingerprint(line)
                .with_hint(
                    Hint::new("Check whether code was omitted before removing this marker.")
                        .with_steps([
                        "Check git/VCS diff to ensure existing code was not accidentally deleted.",
                        "Replace the placeholder comment with complete, working code.",
                    ]),
                ),
            );
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SmellsLinter;
    use camino::Utf8Path;
    use lintpile_core::{Linter, LintpileConfig};
    #[test]
    fn placeholders_require_standalone_comments_not_multiline_data() {
        let linter = SmellsLinter::load_with_builtins(Utf8Path::new("."), true, &[]).unwrap();
        let cases = [
            ("f.py", "s='''\n# ... existing code ...\n'''\nx=1 # ... existing code ...\n# é ... OMITTED ...\r\n"),
            ("f.rs", "const S:&str=r#\"\n// ... existing code ...\n\"#;\n/* é ... OMITTED ... */\n"),
            ("f.lua", "local s=[=[\n-- ... existing code ...\n]=]\n-- é ... OMITTED ...\n"),
            ("f.cpp", "#define X \"... existing code ...\"\n/* ok */ const char* s=\"... existing code ...\";\n/*\n * é ... OMITTED ...\n */\n"),
            ("f.ps1", "# résumé\r\n  # é ... OMITTED ...\n"),
        ];
        for (file, source) in cases {
            let ctx = FileContext::from_bytes(file.into(), file.into(), source.as_bytes().to_vec());
            let hits: Vec<_> = linter
                .check_file(&ctx, &LintpileConfig::default())
                .into_iter()
                .filter(|d| d.rule_id == RULE_AI_PLACEHOLDER_COMMENT)
                .collect();
            assert_eq!(hits.len(), 1, "{file}: {hits:?}");
            assert_eq!(
                ctx.snippet(hits[0].location.span.unwrap()),
                Some("... OMITTED ...")
            );
        }
    }
}
