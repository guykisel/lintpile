use super::{LINTER_NAME, RULE_AI_PLACEHOLDER_COMMENT};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, RuleCategory, Severity, SourceSlice, Span,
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
        let Some(comment) = SourceSlice::new(text).get(span.start..span.end) else {
            continue;
        };
        let before = &text[..span.start];
        if before
            .chars()
            .rev()
            .take_while(|c| *c != '\n')
            .all(char::is_whitespace)
        {
            check_marker(ctx, comment, diags);
        }
    }
}

// PowerShell's single-quote-character and double-quote-character classes
// (language specification §2.3.5.2). Feed the grammar the equivalent terminal
// with its original UTF-8 width. Only the parser decides whether it delimits
// a string; comment contents and diagnostic slices still use the source.
struct PowerShellInput;

impl tree_sitter::Decode for PowerShellInput {
    fn decode(bytes: &[u8]) -> (i32, u32) {
        // The callback can receive the entire remaining file for each scalar.
        let prefix = &bytes[..bytes.len().min(4)];
        let Some(ch) = prefix
            .utf8_chunks()
            .next()
            .and_then(|chunk| chunk.valid().chars().next())
        else {
            return (-1, 1);
        };
        let terminal = match ch {
            '‘'..='‛' => '\'',
            '“'..='„' => '"',
            _ => ch,
        };
        (terminal as i32, u32::try_from(ch.len_utf8()).unwrap_or(1))
    }
}

fn parse_powershell(parser: &mut tree_sitter::Parser, bytes: &[u8]) -> Option<tree_sitter::Tree> {
    // All seven additional quote characters start with 0xE2 in UTF-8.
    if !bytes.contains(&0xe2) {
        return parser.parse(bytes, None);
    }
    parser.parse_custom_encoding::<PowerShellInput, _, _>(
        &mut |offset, _| bytes.get(offset..).unwrap_or_default(),
        None,
        None,
    )
}

// PowerShell accepts horizontal tabs before the opening newline. The 0.26.6
// expandable here-string production only accepts spaces. Retry a failed parse
// with just these gaps normalized, preserving all original byte coordinates.
fn retry_headers(text: &str) -> Option<Vec<u8>> {
    let mut scratch = None;
    for (index, quote) in text.match_indices(['"', '“', '”', '„']) {
        if !text[..index].ends_with('@') {
            continue;
        }
        let start = index + quote.len();
        let tail = &text[start..];
        let rest = tail.trim_start_matches([' ', '\t']);
        let gap = &tail[..tail.len() - rest.len()];
        if gap.contains('\t') && (rest.starts_with('\n') || rest.starts_with("\r\n")) {
            let bytes = scratch.get_or_insert_with(|| text.as_bytes().to_vec());
            bytes[start..start + gap.len()].fill(b' ');
        }
    }
    scratch
}

// PowerShell is not an ast-grep SupportLang. Use the same tree-sitter runtime
// directly and never fall back to matching raw lines after parser recovery.
fn powershell_comments(text: &str) -> Option<Vec<Span>> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_powershell::LANGUAGE.into())
        .ok()?;
    let mut tree = parse_powershell(&mut parser, text.as_bytes())?;
    if tree.root_node().has_error()
        && let Some(bytes) = retry_headers(text)
    {
        tree = parse_powershell(&mut parser, &bytes)?;
    }
    let spans = comment_ranges(&tree);
    // 0.26.6 requires a statement and recovers a comment-only file as ERROR.
    // Accept recovery only when the parser accounted for every non-space byte
    // as a comment. An unterminated string leaves its opener outside the spans.
    if tree.root_node().has_error() {
        let mut end = 0;
        for span in &spans {
            if !text[end..span.start].trim().is_empty() {
                return None;
            }
            end = span.end;
        }
        if !text[end..].trim().is_empty() {
            return None;
        }
    }
    Some(spans)
}

fn comment_ranges(tree: &tree_sitter::Tree) -> Vec<Span> {
    let mut comments = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.kind() == "comment" {
            comments.push(Span::new(node.start_byte(), node.end_byte()));
        }
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return comments;
                }
            }
        }
    }
}

/// Source paths handled by the dedicated PowerShell parser, not ast-grep.
pub(super) fn is_powershell(path: &camino::Utf8Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["ps1", "psm1", "psd1"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    })
}

pub(super) fn fallback_comments(ctx: &FileContext, text: &str, diags: &mut Vec<Diagnostic>) {
    if is_powershell(&ctx.rel_path) {
        if let Some(spans) = powershell_comments(text) {
            check_comments(ctx, text, &spans, diags);
        }
        return;
    }
    // Retain the legacy standalone-line heuristic for unsupported languages.
    // lintpile-ignore-next-line[project/physical-line-syntax]: Compatibility for files without a comment grammar.
    for source in SourceSlice::new(text).lines() {
        let line = source.text();
        if ["//", "#", "--", "/*"]
            .iter()
            .any(|prefix| line.trim_start().starts_with(prefix))
        {
            check_marker(ctx, source, diags);
        }
    }
}

// rule-source: smells/ai-placeholder-comment scan
fn check_marker(ctx: &FileContext, source: SourceSlice<'_>, diags: &mut Vec<Diagnostic>) {
    let line = source.text();
    if !line.contains("...") {
        return;
    }
    let lower = line.to_ascii_lowercase();
    for phrase in AI_PLACEHOLDER_PHRASES {
        if let Some(pos) = lower.find(phrase) {
            let Some(found) = source.get(pos..pos + phrase.len()) else {
                continue;
            };
            let loc = ctx.location(found.span());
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
    fn marker_offsets(file: &str, text: &str) -> Vec<usize> {
        let ctx = FileContext::from_bytes(file.into(), file.into(), text.as_bytes().to_vec());
        let mut hits = Vec::new();
        fallback_comments(&ctx, text, &mut hits);
        hits.into_iter()
            .map(|hit| {
                let span = hit.location.span.unwrap();
                assert_eq!(&text[span.start..span.end], "... existing code ...");
                span.start
            })
            .collect()
    }

    #[test]
    fn powershell_quote_classes_preserve_original_offsets() {
        for quotes in ["'‘’‚‛", "\"“”„"] {
            for open in quotes.chars() {
                for close in quotes.chars() {
                    for (prefix, suffix) in [
                        (format!("{open}雪🌲"), format!("é{close}")),
                        (format!("@{open}\t"), format!("{close}@")),
                    ] {
                        let text = format!("$s = {prefix}\r\n# ... existing code ...\r\n{suffix}\r\n# ... existing code ...\r\n");
                        assert_eq!(
                            marker_offsets("a.ps1", &text),
                            [text.rfind("... existing").unwrap()],
                            "{text:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn powershell_punctuation_is_not_always_a_delimiter() {
        for prefix in [
            "# it’s “fine”",
            "$s = \"it’s\n# ... existing code ...\nOK\"",
            "$s = \"`“a\n# ... existing code ...\nb`”\"",
        ] {
            let text = format!("{prefix}\n# ... existing code ...\n");
            assert_eq!(
                marker_offsets("a.ps1", &text),
                [text.rfind("... existing").unwrap()]
            );
        }
        let text = "$s = ‟a\n# ... existing code ...\nb‟\n# ... existing code ...\n";
        assert_eq!(marker_offsets("a.ps1", text).len(), 2);
    }

    #[test]
    fn powershell_comment_only_files_still_report() {
        for text in [
            "# ... existing code ...\n",
            "<# ... existing code ... #>\n",
            "# résumé\r\n<#\r\n... existing code ...\r\n#>\r\n",
        ] {
            assert_eq!(
                marker_offsets("only.ps1", text),
                [text.find("... existing").unwrap()]
            );
        }
    }

    #[test]
    fn powershell_data_and_standalone_markers_have_distinct_ranges() {
        for quote in ["'", "\""] {
            for newline in ["\n", "\r\n"] {
                for gap in ["", " ", "\t"] {
                    let text = format!("$s = @{quote}{gap}{newline}# ... existing code ...{newline}{quote}@{newline}# é ... existing code ...{newline}");
                    assert_eq!(
                        marker_offsets("a.ps1", &text),
                        [text.rfind("... existing").unwrap()],
                        "{text:?}"
                    );
                }
            }
            let broken = format!("$s = @{quote}\n# ... existing code ...\n");
            assert_eq!(marker_offsets("a.ps1", &broken), Vec::<usize>::new());
        }
        for file in ["a.PS1", "a.psm1", "a.PsM1", "a.psd1", "a.PSD1"] {
            let text = "$s = \"\n# ... existing code ...\n\"\n# normal\n$x = 1 # ... existing code ...\n<# ... existing code ... #>\n<#\n ... existing code ...\n#>\n";
            let expected: Vec<_> = text
                .match_indices("... existing code ...")
                .skip(2)
                .map(|(i, _)| i)
                .collect();
            assert_eq!(marker_offsets(file, text), expected, "{file}");
        }
    }

    #[test]
    fn markdown_skips_source_size_and_placeholder_checks() {
        let linter = SmellsLinter::from_yaml_str("").unwrap();
        let mut cfg = LintpileConfig::default();
        cfg.linters.yaml.smells.max_file_lines = 1;
        for path in ["guide.md", "guide.MARKDOWN", "guide.markdown.txt"] {
            let ctx = FileContext::from_bytes(
                path.into(),
                path.into(),
                b"Heading\n# ... existing code ...\n".to_vec(),
            );
            let hits = linter.check_file(&ctx, &cfg);
            for rule in [
                crate::structural::RULE_FILE_TOO_LARGE,
                RULE_AI_PLACEHOLDER_COMMENT,
            ] {
                assert_eq!(
                    hits.iter().any(|hit| hit.rule_id == rule),
                    path == "guide.markdown.txt",
                    "{path}: {rule}"
                );
            }
        }
    }

    #[test]
    fn placeholders_require_standalone_comments_not_multiline_data() {
        let linter = SmellsLinter::load_with_builtins(Utf8Path::new("."), true, &[]).unwrap();
        let cases = [
            ("f.py", "s='''\n# ... existing code ...\n'''\nx=1 # ... existing code ...\n# é ... OMITTED ...\r\n"),
            ("f.rs", "const S:&str=r#\"\n// ... existing code ...\n\"#;\n/* é ... OMITTED ... */\n"),
            ("f.lua", "local s=[=[\n-- ... existing code ...\n]=]\n-- é ... OMITTED ...\n"),
            ("f.cpp", "#define X \"... existing code ...\"\n/* ok */ const char* s=\"... existing code ...\";\n/*\n * é ... OMITTED ...\n */\n"),
            ("f.ps1", "# résumé\r\n  # é ... OMITTED ...\n"),
            ("f.as", "// résumé\r\n  // é ... OMITTED ...\n"),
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
