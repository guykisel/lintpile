mod absolute_paths;
use absolute_paths::check_absolute_paths;
#[cfg(test)]
mod coverage_tests;
mod file_kind;
mod gamemaker;
mod git_lfs;
mod git_text;
mod native;
mod nfc;
mod symlinks;

use file_kind::FileKind;
use std::collections::BTreeMap;

use lintpile_core::{
    Confidence, Diagnostic, FileContext, FileInput, Fix, FixSafety, Hint, LineEndingStyle, Linter,
    LintpileConfig, Location, RuleCategory, RuleMetadata, Severity, Span, TextEdit,
    WorkspaceContext,
};

pub const LINTER_NAME: &str = "files";

pub const RULE_NO_BOM: &str = "files/no-bom";
pub const RULE_UTF8_ENCODING: &str = "files/utf8-encoding";
pub const RULE_LINE_ENDINGS: &str = "files/line-endings";
pub const RULE_FINAL_NEWLINE: &str = "files/final-newline";
pub const RULE_NO_TRAILING_WHITESPACE: &str = "files/no-trailing-whitespace";
pub const RULE_NO_ABSOLUTE_PATHS: &str = "files/no-absolute-paths";
pub const RULE_CROSS_PLATFORM_PATH: &str = "files/cross-platform-path";
pub const RULE_MAX_FILE_SIZE: &str = "files/max-file-size";
pub const RULE_VALID_SYMLINKS: &str = "files/valid-symlinks";
pub const RULE_NO_BIDI_TROJAN_SOURCE: &str = "files/no-bidi-trojan-source";
pub const RULE_NO_MERGE_CONFLICTS: &str = "files/no-merge-conflicts";
pub const RULE_NO_UNEXPECTED_EXECUTABLE: &str = "files/no-unexpected-executable";

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const WINDOWS_INVALID_CHARS: &[char] = &['<', '>', ':', '"', '|', '?', '*'];

/// First-party file hygiene & security linter: encodings, BOM, line endings, whitespace,
/// hardcoded absolute paths, cross-platform paths/case-collisions, Trojan Source `BiDi` / Unicode
/// tag prompt-injection characters, merge conflict markers, symlinks, and file size budgets.
#[derive(Debug, Default)]
pub struct FilesLinter;

impl FilesLinter {
    pub fn new() -> Self {
        Self
    }
}

const DEFAULT_CONFIDENCE: Confidence = Confidence::High;

fn rule_meta(
    id: &str,
    name: &str,
    description: &str,
    default_severity: Severity,
    category: RuleCategory,
    fixable: bool,
    tags: &[&str],
) -> RuleMetadata {
    RuleMetadata {
        id: id.to_string(),
        linter: LINTER_NAME.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        default_severity,
        category,
        confidence: DEFAULT_CONFIDENCE,
        fixable,
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        requires: BTreeMap::new(),
        maturity: lintpile_core::RuleMaturity::Unassessed,
        docs_url: None,
    }
}

impl Linter for FilesLinter {
    // rule-source: files/lost-symlink metadata
    fn check_replaced_symlink(
        &self,
        path: &camino::Utf8Path,
        config: &LintpileConfig,
    ) -> Option<Diagnostic> {
        config
            .linters
            .files
            .enabled
            .then(|| symlinks::replacement(path))
    }

    fn git_text_rule(&self, config: &LintpileConfig) -> Option<lintpile_core::rule::GitTextRule> {
        git_text::rule(config)
    }

    fn git_attribute_rules(
        &self,
        config: &LintpileConfig,
    ) -> lintpile_core::rule::GitAttributeRules {
        lintpile_core::rule::GitAttributeRules {
            text: self.git_text_rule(config),
            filter: git_lfs::rule(config),
        }
    }

    fn expects_source(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        config.linters.files.enabled
            && (gamemaker::is_project(path)
                || matches!(
                    path.extension().and_then(FileKind::from_extension),
                    Some(FileKind::Text | FileKind::Script | FileKind::Shader)
                ))
    }

    fn file_input(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> FileInput {
        if self.expects_source(path, config) {
            FileInput::Text
        } else {
            native::encoding_input(path, config)
        }
    }

    fn name(&self) -> &str {
        LINTER_NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        let mut rules = vec![
            git_lfs::metadata(),
            git_text::metadata(),
            symlinks::metadata(),
        ];
        rules.extend(gamemaker::metadata());
        rules.extend(native::encoding_rules());
        rules.extend([
            rule_meta(
                RULE_LINE_ENDINGS,
                "Consistent line endings",
                "Enforces configured LF or CRLF line endings and flags mixed line endings.",
                Severity::Warning,
                RuleCategory::Hygiene,
                true,
                &["files", "formatting", "cross-platform"],
            ),
            rule_meta(
                RULE_FINAL_NEWLINE,
                "Require final newline",
                "Ensures non-empty text files end with a trailing newline.",
                Severity::Warning,
                RuleCategory::Hygiene,
                true,
                &["files", "formatting"],
            ),
            rule_meta(
                RULE_NO_TRAILING_WHITESPACE,
                "Forbid trailing whitespace",
                "Flags trailing spaces or tabs at the end of lines.",
                Severity::Warning,
                RuleCategory::Hygiene,
                true,
                &["files", "formatting"],
            ),
            rule_meta(
                RULE_NO_ABSOLUTE_PATHS,
                "Forbid hardcoded absolute paths",
                "Detects machine-specific Windows/macOS/Linux user directory paths. Documentation, tests, fixtures and parser-recognized comments receive hints by default.",
                Severity::Error,
                RuleCategory::Hygiene,
                false,
                &["files", "portability", "cross-platform"],
            ),
            rule_meta(
                RULE_CROSS_PLATFORM_PATH,
                "Cross-platform safe file paths",
                "Checks for Windows-illegal filename characters, reserved names, excessive path length, case-insensitive path collisions, and opt-in Unicode NFC collisions.",
                Severity::Error,
                RuleCategory::Hygiene,
                false,
                &["files", "portability", "cross-platform"],
            ),
        ]);
        rules.extend(native::metadata_rules());
        rules.extend([
            rule_meta(
                RULE_VALID_SYMLINKS,
                "Valid repository-local symlinks",
                "Detects broken symlinks or symlinks pointing outside the repository root.",
                Severity::Error,
                RuleCategory::Correctness,
                false,
                &["files", "portability", "cross-platform"],
            ),
            rule_meta(
                RULE_NO_BIDI_TROJAN_SOURCE,
                "Forbid Trojan Source BiDi & invisible Unicode Tag characters",
                "Detects Unicode bidirectional spoofing controls (CVE-2021-42574) and invisible Unicode Tag prompt-injection characters (U+E0000..U+E007F).",
                Severity::Error,
                RuleCategory::Security,
                false,
                &["files", "security", "unicode", "ai-safety"],
            ),
            rule_meta(
                RULE_NO_MERGE_CONFLICTS,
                "Forbid leftover VCS merge conflict markers",
                "Detects unresolved `<<<<<<<`, `=======`, and `>>>>>>>` merge conflict markers in text, config, or scene files.",
                Severity::Error,
                RuleCategory::Correctness,
                false,
                &["files", "vcs", "correctness"],
            ),
            rule_meta(
                RULE_NO_UNEXPECTED_EXECUTABLE,
                "Forbid unexpected executable permissions on non-script files",
                "Flags executable source, config, or game asset files by extension. Symlink permissions do not describe the target.",
                Severity::Warning,
                RuleCategory::Hygiene,
                false,
                &["files", "permissions", "cross-platform"],
            ),
        ]);
        rules
    }

    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        Self::check_with_path_examples(ctx, config, Vec::new)
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        let cfg = &config.linters.files;
        if !cfg.enabled {
            return Vec::new();
        }
        let mut diags = Vec::new();
        if cfg.forbid_broken_symlinks {
            symlinks::check_workspace_symlinks(ctx, &mut diags);
        }
        if cfg.check_case_collisions {
            check_workspace_case_collisions(ctx, &mut diags);
        }
        if cfg.check_nfc_collisions {
            nfc::check_collisions(ctx, cfg.check_case_collisions, &mut diags);
        }
        diags
    }
}

impl FilesLinter {
    fn check_with_path_examples(
        ctx: &FileContext,
        config: &LintpileConfig,
        parse: impl FnOnce() -> Vec<Span>,
    ) -> Vec<Diagnostic> {
        let cfg = &config.linters.files;
        if !cfg.enabled {
            return Vec::new();
        }

        let mut diags = Vec::new();

        // Path portability and metadata checks apply to all files (binary, large, and text alike).
        check_path_portability(ctx, cfg.max_path_length, &mut diags);

        native::check_metadata(ctx, cfg, &mut diags);

        // rule-source: files/no-unexpected-executable metadata
        if cfg.check_unexpected_executable
            && !ctx.metadata.is_symlink
            && ctx.metadata.is_executable
            && let Some(ext) = ctx.extension()
            && matches!(
                FileKind::from_extension(ext),
                Some(FileKind::Text | FileKind::Asset)
            )
        {
            diags.push(
                Diagnostic::new(
                    RULE_NO_UNEXPECTED_EXECUTABLE,
                    LINTER_NAME,
                    Severity::Warning,
                    format!("non-script file `.{ext}` has executable permission bit set"),
                    Location::file(ctx.rel_path.clone()),
                )
                .with_category(RuleCategory::Hygiene)
                .with_hint(Hint::new("Clear the executable bit (`chmod -x <file>`).")),
            );
        }

        native::check_encoding(ctx, config, &mut diags);
        if ctx.is_binary || ctx.text().is_none() {
            return diags;
        }

        gamemaker::check(ctx, &mut diags);

        if cfg.forbid_bidi_trojan_source {
            check_bidi_and_tag_chars(ctx, &mut diags);
        }

        if cfg.forbid_merge_conflicts {
            check_merge_conflict_markers(ctx, &mut diags);
        }

        if cfg.require_final_newline {
            check_final_newline(ctx, cfg.line_ending, &mut diags);
        }

        if cfg.forbid_trailing_whitespace {
            check_trailing_whitespace(ctx, &mut diags);
        }

        check_line_endings(ctx, cfg.line_ending, &mut diags);

        if cfg.forbid_absolute_paths {
            check_absolute_paths(ctx, &mut diags, parse);
        }

        diags
    }
}

fn case_key(path: &camino::Utf8Path) -> String {
    path.as_str().replace('\\', "/").to_lowercase()
}

fn check_workspace_case_collisions(ctx: &WorkspaceContext, diags: &mut Vec<Diagnostic>) {
    let mut by_lower: BTreeMap<String, Vec<&camino::Utf8Path>> = BTreeMap::new();
    for f in &ctx.files {
        by_lower
            .entry(case_key(&f.rel_path))
            .or_default()
            .push(f.rel_path.as_path());
    }
    for paths in by_lower.values().filter(|p| p.len() > 1) {
        let primary = paths[0];
        // The message also contributes to the fingerprint. Match the slash
        // spelling used by Git without changing the reported locations.
        let display_path = primary.as_str().replace('\\', "/");
        let mut diag = Diagnostic::new(
            RULE_CROSS_PLATFORM_PATH,
            LINTER_NAME,
            Severity::Error,
            format!(
                "case-insensitive path collision detected (`{display_path}` collides with {} other path(s))",
                paths.len() - 1
            ),
            Location::file(primary),
        )
        .with_category(RuleCategory::Hygiene)
        .with_hint(
            Hint::new("Rename colliding files so paths are unique even on case-insensitive filesystems (Windows/macOS).")
                .with_steps([
                    "Choose one canonical casing across the repository.",
                    "Rename the conflicting file via your VCS (`git mv` / `p4 move`).",
                ]),
        );
        for other in &paths[1..] {
            diag = diag.with_related(
                Location::file(*other),
                format!("collides with `{display_path}` on case-insensitive filesystems"),
            );
        }
        diags.push(diag);
    }
}

fn is_dangerous_bidi_or_tag(ch: char) -> Option<&'static str> {
    match ch {
        '\u{202A}'..='\u{202E}'
        | '\u{2066}'..='\u{2069}'
        | '\u{061C}'
        | '\u{200E}'
        | '\u{200F}' => {
            Some("Unicode bidirectional control character (Trojan Source CVE-2021-42574)")
        }
        '\u{E0000}'..='\u{E007F}' => {
            Some("invisible Unicode Tag character (hidden prompt-injection vector)")
        }
        _ => None,
    }
}

// rule-source: files/no-bidi-trojan-source scan
fn check_bidi_and_tag_chars(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    for (idx, ch) in text.char_indices() {
        if let Some(kind) = is_dangerous_bidi_or_tag(ch) {
            let span = Span::new(idx, idx + ch.len_utf8());
            let loc = ctx.location(span);
            diags.push(
                Diagnostic::new(
                    RULE_NO_BIDI_TROJAN_SOURCE,
                    LINTER_NAME,
                    Severity::Error,
                    format!("detected {kind} (`U+{:04X}`)", ch as u32),
                    loc,
                )
                .with_category(RuleCategory::Security)
                .with_hint(
                    Hint::new("Remove hidden Unicode directional/tag control characters or encode intentional characters using explicit escape sequences.")
                        .with_steps([
                            "Inspect the surrounding tokens carefully for visual spoofing or hidden instructions.",
                            "Replace with ASCII or an explicit Unicode escape (`\\u{...}`) if genuinely needed in a localized string.",
                        ]),
                ),
            );
        }
    }
}

// rule-source: files/no-merge-conflicts scan
fn check_merge_conflict_markers(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let Some(file) = ctx.source() else { return };
    let mut in_conflict = false;
    for source in file.lines() {
        let line = source.text();
        let start = line.starts_with("<<<<<<< ") || line == "<<<<<<<";
        let end = line.starts_with(">>>>>>> ") || line == ">>>>>>>";
        // A lone separator is common in Markdown and reStructuredText.
        if start || (end && !in_conflict) {
            let message = if start {
                "unresolved VCS merge conflict start marker (`<<<<<<<`)"
            } else {
                "unmatched VCS merge conflict end marker (`>>>>>>>`)"
            };
            let loc = ctx.location(source.span());
            diags.push(
                Diagnostic::new(
                    RULE_NO_MERGE_CONFLICTS,
                    LINTER_NAME,
                    Severity::Error,
                    message,
                    loc,
                )
                .with_category(RuleCategory::Correctness)
                .with_hint(Hint::new(
                    "Resolve the merge conflict completely and remove all `<<<<<<<`, `=======`, and `>>>>>>>` markers.",
                )),
            );
        }
        if start {
            in_conflict = true;
        } else if end {
            in_conflict = false;
        }
    }
}

// Any path may be consumed as exact bytes. Newline edits are not safe.
// rule-source: files/line-endings scan
fn check_line_endings(ctx: &FileContext, expected: LineEndingStyle, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    let edits = match expected {
        LineEndingStyle::Lf => collect_non_lf_edits(text.as_bytes()),
        LineEndingStyle::Crlf => collect_non_crlf_edits(text.as_bytes()),
    };
    let Some(first) = edits.first() else { return };
    let span = first.span;
    let expected_name = match expected {
        LineEndingStyle::Lf => "LF (`\\n`)",
        LineEndingStyle::Crlf => "CRLF (`\\r\\n`)",
    };
    let loc = ctx.location(span);
    diags.push(
        Diagnostic::new(
            RULE_LINE_ENDINGS,
            LINTER_NAME,
            Severity::Warning,
            format!(
                "found {} line ending(s) not matching expected {expected_name}",
                edits.len()
            ),
            loc,
        )
        .with_category(RuleCategory::Hygiene)
        .with_fix(Fix {
            message: format!("Normalize all line endings to {expected_name}"),
            safety: FixSafety::Unsafe,
            edits,
        }),
    );
}

fn collect_non_lf_edits(bytes: &[u8]) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            let end = if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i + 2
            } else {
                i + 1
            };
            edits.push(TextEdit {
                span: Span::new(i, end),
                replacement: "\n".to_string(),
            });
            i = end;
        } else {
            i += 1;
        }
    }
    edits
}

fn collect_non_crlf_edits(bytes: &[u8]) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' && (i == 0 || bytes[i - 1] != b'\r') {
            edits.push(TextEdit {
                span: Span::new(i, i + 1),
                replacement: "\r\n".to_string(),
            });
        }
    }
    edits
}

// rule-source: files/final-newline scan
fn check_final_newline(ctx: &FileContext, style: LineEndingStyle, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    if text.is_empty() || text.ends_with('\n') {
        return;
    }
    let end = text.len();
    let span = Span::new(end, end);
    let replacement = match style {
        LineEndingStyle::Lf => "\n",
        LineEndingStyle::Crlf => "\r\n",
    };
    let loc = ctx.location(span);
    diags.push(
        Diagnostic::new(
            RULE_FINAL_NEWLINE,
            LINTER_NAME,
            Severity::Warning,
            "file does not end with a trailing newline",
            loc,
        )
        .with_category(RuleCategory::Hygiene)
        .with_fix(Fix {
            message: "Append trailing newline".to_string(),
            safety: FixSafety::Unsafe,
            edits: vec![TextEdit {
                span,
                replacement: replacement.to_string(),
            }],
        }),
    );
}

// rule-source: files/no-trailing-whitespace scan
fn check_trailing_whitespace(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    // Markdown uses two trailing spaces for explicit line breaks; skip `.md` files.
    if ctx
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return;
    }
    let Some(file) = ctx.source() else { return };
    for source in file.lines() {
        let content = source.text();
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() < content.len()
            && let Some(suffix) = source.get(trimmed.len()..content.len())
        {
            let span = suffix.span();
            let loc = ctx.location(span);
            diags.push(
                Diagnostic::new(
                    RULE_NO_TRAILING_WHITESPACE,
                    LINTER_NAME,
                    Severity::Warning,
                    "trailing whitespace at end of line",
                    loc,
                )
                .with_category(RuleCategory::Hygiene)
                .with_context_fingerprint(content)
                .with_fix(Fix {
                    message: "Remove trailing whitespace (review literal contents)".to_string(),
                    safety: FixSafety::Unsafe,
                    edits: vec![TextEdit {
                        span,
                        replacement: String::new(),
                    }],
                }),
            );
        }
    }
}

// rule-source: files/cross-platform-path paths
fn check_path_portability(ctx: &FileContext, max_path_length: usize, diags: &mut Vec<Diagnostic>) {
    let rel = ctx.rel_path.as_str();
    if rel.len() > max_path_length {
        diags.push(
            Diagnostic::new(
                RULE_CROSS_PLATFORM_PATH,
                LINTER_NAME,
                Severity::Warning,
                format!(
                    "relative path length ({}) exceeds limit ({max_path_length})",
                    rel.len()
                ),
                Location::file(ctx.rel_path.clone()),
            )
            .with_category(RuleCategory::Hygiene)
            .with_hint(Hint::new(
                "Shorten nested directory or file names to avoid Windows MAX_PATH and Unreal cook path-length failures.",
            )),
        );
    }

    for component in ctx.rel_path.components() {
        // Drive, UNC and verbatim prefixes describe the root, not a file name.
        let camino::Utf8Component::Normal(seg) = component else {
            continue;
        };
        if let Some(bad) = seg.chars().find(|c| WINDOWS_INVALID_CHARS.contains(c)) {
            diags.push(
                Diagnostic::new(
                    RULE_CROSS_PLATFORM_PATH,
                    LINTER_NAME,
                    Severity::Error,
                    format!("path segment `{seg}` contains Windows-illegal character `{bad}`"),
                    Location::file(ctx.rel_path.clone()),
                )
                .with_category(RuleCategory::Hygiene)
                .with_hint(Hint::new(
                    "Rename this file/folder without `< > : \" | ? *` characters.",
                )),
            );
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            diags.push(
                Diagnostic::new(
                    RULE_CROSS_PLATFORM_PATH,
                    LINTER_NAME,
                    Severity::Error,
                    format!(
                        "path segment `{seg}` ends with a trailing dot or space (invalid on Windows)"
                    ),
                    Location::file(ctx.rel_path.clone()),
                )
                .with_category(RuleCategory::Hygiene)
                .with_hint(Hint::new(
                    "Remove trailing dots/spaces from the file or directory name.",
                )),
            );
        }
        let stem = seg.split('.').next().unwrap_or(seg);
        if WINDOWS_RESERVED_NAMES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(stem))
        {
            diags.push(
                Diagnostic::new(
                    RULE_CROSS_PLATFORM_PATH,
                    LINTER_NAME,
                    Severity::Error,
                    format!("path segment `{seg}` uses Windows-reserved device name `{stem}`"),
                    Location::file(ctx.rel_path.clone()),
                )
                .with_category(RuleCategory::Hygiene)
                .with_hint(Hint::new(
                    "Rename the file/folder to avoid reserved Windows device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9).",
                )),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;
    use lintpile_core::{FileMetadata, WorkspaceFileSummary};
    use lintpile_test_support::{assert_proposals, Proposal::Exact};

    use super::*;

    pub(super) fn ctx_from(rel: &str, bytes: &[u8]) -> FileContext {
        FileContext::from_bytes(
            Utf8PathBuf::from(rel),
            Utf8PathBuf::from(rel),
            bytes.to_vec(),
        )
    }

    #[cfg(windows)]
    #[test]
    fn portability_checks_names_below_windows_roots() {
        for root in [r"C:\work", r"\\server\share", r"\\?\C:\work"] {
            for (file, expected) in [("fine.txt", 0), ("CON.txt", 1), ("bad?.txt", 1)] {
                let ctx = ctx_from(&format!(r"{root}\{file}"), b"ok\n");
                let mut findings = Vec::new();
                check_path_portability(&ctx, 260, &mut findings);
                assert_eq!(findings.len(), expected, "{root} {file}");
            }
        }
    }

    #[test]
    fn whitespace_edit_only_covers_the_suffix_after_unicode_and_crlf() {
        let ctx = ctx_from("config.txt", "λ\r\n\r\né \t\r\nend\r\n".as_bytes());
        let diags = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        let span = Span::new(8, 10);
        assert_eq!(ctx.snippet(span), Some(" \t"));
        let remove = TextEdit {
            span,
            replacement: String::new(),
        };
        assert_proposals(
            &diags,
            "config.txt",
            RULE_NO_TRAILING_WHITESPACE,
            &[(span, Exact(FixSafety::Unsafe, &[remove]))],
        );
    }

    #[test]
    fn nul_in_raster_blocks_hygiene_but_text_has_a_grouped_proposal() {
        let scan = |path, bytes| {
            FilesLinter::new().check_file(&ctx_from(path, bytes), &LintpileConfig::default())
        };
        let raster = scan("tile.ppm", b"P6\n2 1\n255\n\0B\r\nCD");
        for rule in [RULE_LINE_ENDINGS, RULE_FINAL_NEWLINE] {
            assert_proposals(&raster, "tile.ppm", rule, &[]);
        }
        let text = scan("dialogue.txt", b"AB\r\nCD\r\n");
        let edits = [Span::new(2, 4), Span::new(6, 8)].map(|span| TextEdit {
            span,
            replacement: "\n".into(),
        });
        assert_proposals(
            &text,
            "dialogue.txt",
            RULE_LINE_ENDINGS,
            &[(Span::new(2, 4), Exact(FixSafety::Unsafe, &edits))],
        );
    }

    #[test]
    fn detects_bom_crlf_trailing_ws_and_missing_newline() {
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(b"hello   \r\nworld");
        let ctx = ctx_from("src/test.txt", &raw);
        let diags = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        let ids: Vec<&str> = diags.iter().map(|d| d.rule_id.as_str()).collect();
        assert!(ids.contains(&RULE_NO_BOM));
        assert!(ids.contains(&RULE_LINE_ENDINGS));
        assert!(ids.contains(&RULE_NO_TRAILING_WHITESPACE));
        assert!(ids.contains(&RULE_FINAL_NEWLINE));
    }

    #[test]
    fn detects_bidi_trojan_source_and_unicode_tag_injection() {
        let payload = "let ok = /*\u{202E} } if (admin) { */ true;\n// \u{E0041}\n";
        let ctx = ctx_from("src/auth.rs", payload.as_bytes());
        let diags = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        let bidi_hits: Vec<_> = diags
            .iter()
            .filter(|d| d.rule_id == RULE_NO_BIDI_TROJAN_SOURCE)
            .collect();
        assert_eq!(bidi_hits.len(), 2);
        assert_eq!(bidi_hits[0].category, RuleCategory::Security);
    }

    #[test]
    fn reports_orphan_closing_marker_once_and_ignores_headings() {
        for (text, expected) in [
            ("Title\n=======\n", 0),
            (">>>>>>> feature\n", 1),
            (
                "<<<<<<< HEAD\r\nx\r\n=======\r\ny\r\n>>>>>>> feature\r\n",
                1,
            ),
        ] {
            let mut diags = Vec::new();
            check_merge_conflict_markers(&ctx_from("file.txt", text.as_bytes()), &mut diags);
            assert_eq!(diags.len(), expected);
        }
    }

    #[test]
    fn detects_merge_conflict_markers_and_unexpected_exec_bit() {
        let meta = FileMetadata {
            size: 32,
            is_executable: true,
            ..FileMetadata::default()
        };
        let conflict = concat!("<<<<<<< HEAD\nfoo\n", "=======\nbar\n", ">>>>>>> main\n");
        let ctx = FileContext::from_bytes_with_meta(
            Utf8PathBuf::from("src/bad.cpp"),
            Utf8PathBuf::from("src/bad.cpp"),
            conflict.as_bytes().to_vec(),
            meta,
        );
        let diags = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        assert!(diags.iter().any(|d| d.rule_id == RULE_NO_MERGE_CONFLICTS));
        assert!(diags
            .iter()
            .any(|d| d.rule_id == RULE_NO_UNEXPECTED_EXECUTABLE));
    }

    #[test]
    fn detects_case_collisions_across_workspace() {
        let check = |paths: &[&str]| {
            let files = paths
                .iter()
                .map(|&path| WorkspaceFileSummary {
                    abs_path: path.into(),
                    rel_path: path.into(),
                    is_binary: false,
                    size: 10,
                    metadata: FileMetadata::default(),
                })
                .collect();
            let ws = WorkspaceContext::with_memory_fs(".".into(), files);
            FilesLinter::new().check_workspace(&ws, &LintpileConfig::default())
        };
        let collision = |paths: &[&str]| {
            let diags = check(paths);
            assert_eq!(diags.len(), 1);
            let diag = &diags[0];
            assert_eq!(diag.rule_id, RULE_CROSS_PLATFORM_PATH);
            assert_eq!(diag.location.path.as_str(), paths[0]);
            assert_eq!(diag.related.len(), paths.len() - 1);
            assert_eq!(diag.related[0].location.path.as_str(), paths[1]);
            diag.fingerprint.clone()
        };
        let id = collision(&["Source/Actor.h", "Source/actor.h"]);
        assert_eq!(id, collision(&[r"Source\Actor.h", r"Source\actor.h"]));
        assert_ne!(id, collision(&["Other/Actor.h", "Other/actor.h"]));
        assert_ne!(
            id,
            collision(&["Source/Actor.h", "Source/actor.h", "Source/ACTOR.h"])
        );
        assert_eq!(check(&["Source/Actor.h", "Other/actor.h"]), []);
    }
}
