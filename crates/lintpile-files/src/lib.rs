mod absolute_paths;
use absolute_paths::check_absolute_paths;
mod file_kind;
mod git_text;

use file_kind::FileKind;
use std::collections::BTreeMap;

use lintpile_core::{
    Confidence, Diagnostic, FileContext, Fix, FixSafety, Hint, LineEndingStyle, Linter,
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
        confidence: Confidence::High,
        fixable,
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        requires: BTreeMap::new(),
        docs_url: None,
    }
}

impl Linter for FilesLinter {
    fn git_text_rule(&self, config: &LintpileConfig) -> Option<lintpile_core::rule::GitTextRule> {
        git_text::rule(config)
    }

    fn expects_source(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        config.linters.files.enabled
            && matches!(
                path.extension().and_then(FileKind::from_extension),
                Some(FileKind::Text | FileKind::Script)
            )
    }

    fn name(&self) -> &str {
        LINTER_NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![
            git_text::metadata(),
            rule_meta(
                RULE_NO_BOM,
                "Forbid Byte Order Mark (BOM)",
                "Detects UTF-8 and UTF-16 BOM headers. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
                Severity::Warning,
                RuleCategory::Hygiene,
                true,
                &["files", "encoding", "cross-platform"],
            ),
            rule_meta(
                RULE_UTF8_ENCODING,
                "Require valid UTF-8 text encoding",
                "Detects non-UTF-8 text. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
                Severity::Error,
                RuleCategory::Hygiene,
                false,
                &["files", "encoding"],
            ),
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
                "Checks for Windows-illegal filename characters, reserved names, excessive path length, and case-insensitive path collisions.",
                Severity::Error,
                RuleCategory::Hygiene,
                false,
                &["files", "portability", "cross-platform"],
            ),
            rule_meta(
                RULE_MAX_FILE_SIZE,
                "Maximum file size limit",
                "Flags oversized files that should be tracked in Git LFS, Perforce typemap, or external asset storage.",
                Severity::Warning,
                RuleCategory::Hygiene,
                false,
                &["files", "vcs", "performance"],
            ),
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
                "Flags files with executable mode set when their extension indicates source code, config, or game assets.",
                Severity::Warning,
                RuleCategory::Hygiene,
                false,
                &["files", "permissions", "cross-platform"],
            ),
        ]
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
            check_workspace_symlinks(ctx, &mut diags);
        }
        if cfg.check_case_collisions {
            check_workspace_case_collisions(ctx, &mut diags);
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

        if let Some(limit) = cfg.max_file_size_bytes {
            if ctx.metadata.size > limit {
                diags.push(
                    Diagnostic::new(
                        RULE_MAX_FILE_SIZE,
                        LINTER_NAME,
                        Severity::Warning,
                        format!(
                            "file size ({} bytes) exceeds configured limit ({limit} bytes)",
                            ctx.metadata.size
                        ),
                        Location::file(ctx.rel_path.clone()),
                    )
                    .with_category(RuleCategory::Hygiene)
                    .with_hint(
                        Hint::new("Store large binary/media files in Git LFS, Perforce binary typemap, or external artifact storage.")
                            .with_steps([
                                "Verify whether this large file belongs in source control.",
                                "If required, track it with Git LFS or increase `linters.files.max_file_size_bytes` in `lintpile.toml`.",
                            ]),
                    ),
                );
            }
        }

        if cfg.check_unexpected_executable && ctx.metadata.is_executable {
            if let Some(ext) = ctx.extension() {
                if matches!(
                    FileKind::from_extension(ext),
                    Some(FileKind::Text | FileKind::Asset)
                ) {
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
            }
        }

        if ctx.is_binary {
            return diags;
        }

        check_encoding(ctx, config, &mut diags);
        if ctx.text().is_none() {
            return diags;
        }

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

fn check_workspace_symlinks(ctx: &WorkspaceContext, diags: &mut Vec<Diagnostic>) {
    for f in ctx.files.iter().filter(|f| f.metadata.is_symlink) {
        let Some(target) = &f.metadata.symlink_target else {
            continue;
        };
        if target.is_absolute() {
            diags.push(
                Diagnostic::new(
                    RULE_VALID_SYMLINKS,
                    LINTER_NAME,
                    Severity::Error,
                    format!("symlink points to absolute path `{target}`"),
                    Location::file(f.rel_path.clone()),
                )
                .with_category(RuleCategory::Correctness)
                .with_hint(Hint::new(
                    "Replace absolute symlinks with repository-relative symlinks or remove the symlink for Windows compatibility.",
                )),
            );
            continue;
        }
        if let Some(resolved) = f.rel_path.parent().map(|p| p.join(target)) {
            if !ctx.fs.exists(&resolved) {
                diags.push(
                    Diagnostic::new(
                        RULE_VALID_SYMLINKS,
                        LINTER_NAME,
                        Severity::Error,
                        format!("broken symlink target `{target}` (resolved `{resolved}` does not exist)"),
                        Location::file(f.rel_path.clone()),
                    )
                    .with_category(RuleCategory::Correctness)
                    .with_hint(Hint::new(
                        "Fix the symlink target or delete the dangling symlink.",
                    )),
                );
            }
        }
    }
}

fn check_workspace_case_collisions(ctx: &WorkspaceContext, diags: &mut Vec<Diagnostic>) {
    let mut by_lower: BTreeMap<String, Vec<&camino::Utf8Path>> = BTreeMap::new();
    for f in &ctx.files {
        let normalized = f.rel_path.as_str().replace('\\', "/").to_lowercase();
        by_lower
            .entry(normalized)
            .or_default()
            .push(f.rel_path.as_path());
    }
    for paths in by_lower.values().filter(|p| p.len() > 1) {
        let primary = paths[0];
        let mut diag = Diagnostic::new(
            RULE_CROSS_PLATFORM_PATH,
            LINTER_NAME,
            Severity::Error,
            format!(
                "case-insensitive path collision detected (`{primary}` collides with {} other path(s))",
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
                format!("collides with `{primary}` on case-insensitive filesystems"),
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

fn check_bidi_and_tag_chars(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    for (idx, ch) in text.char_indices() {
        if let Some(kind) = is_dangerous_bidi_or_tag(ch) {
            let span = Span::new(idx, idx + ch.len_utf8());
            let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(idx));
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

fn check_merge_conflict_markers(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    let mut offset = 0usize;
    let mut in_conflict = false;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let start = line.starts_with("<<<<<<< ") || line == "<<<<<<<";
        let end = line.starts_with(">>>>>>> ") || line == ">>>>>>>";
        // A lone separator is common in Markdown and reStructuredText.
        if start || (end && !in_conflict) {
            let message = if start {
                "unresolved VCS merge conflict start marker (`<<<<<<<`)"
            } else {
                "unmatched VCS merge conflict end marker (`>>>>>>>`)"
            };
            let span = Span::new(offset, offset + line.len());
            let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(offset));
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
        offset += raw_line.len();
    }
}

// Any path, even source code, may be consumed as exact bytes. A file-local
// check cannot establish that BOM, newline or whitespace edits are harmless.
fn check_bom(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    if ctx.bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let span = Span::new(0, 3);
        let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(0));
        diags.push(
            Diagnostic::new(
                RULE_NO_BOM,
                LINTER_NAME,
                Severity::Warning,
                "file starts with a UTF-8 Byte Order Mark (BOM)",
                loc,
            )
            .with_category(RuleCategory::Hygiene)
            .with_fix(Fix {
                message: "Remove UTF-8 BOM".to_string(),
                safety: FixSafety::Unsafe,
                edits: vec![TextEdit {
                    span,
                    replacement: String::new(),
                }],
            }),
        );
    } else if ctx.bytes.starts_with(&[0xFF, 0xFE]) || ctx.bytes.starts_with(&[0xFE, 0xFF]) {
        let loc = Location::file(ctx.rel_path.clone());
        diags.push(
            Diagnostic::new(
                RULE_NO_BOM,
                LINTER_NAME,
                Severity::Error,
                "file starts with a UTF-16 Byte Order Mark (BOM)",
                loc,
            )
            .with_category(RuleCategory::Hygiene)
            .with_hint(Hint::new(
                "Re-save this file as UTF-8 without BOM so cross-platform tools and compilers read it consistently.",
            )),
        );
    }
}

fn check_encoding(ctx: &FileContext, config: &LintpileConfig, diags: &mut Vec<Diagnostic>) {
    let cfg = &config.linters.files;
    // UE localization serializers deliberately emit Unicode. An explicit rule
    // override can still require a uniform encoding for a particular toolchain.
    let localization = is_utf16_unreal_localization(ctx);
    let enforce = |rule: &str| !localization || config.rules.contains_key(rule);
    if cfg.forbid_bom && enforce(RULE_NO_BOM) {
        check_bom(ctx, diags);
    }
    if cfg.check_utf8
        && ctx.text().is_none()
        && !ctx.bytes.is_empty()
        && enforce(RULE_UTF8_ENCODING)
    {
        check_non_utf8(ctx, diags);
    }
}

// Recognize the envelope, not the validity of translations or the engine version.
// Do not substitute decoded text into FileContext: offsets refer to original bytes.
fn is_utf16_unreal_localization(ctx: &FileContext) -> bool {
    let Some(bytes) = ctx.bytes.strip_prefix(&[0xff, 0xfe]) else {
        return false;
    };
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() || !matches!(ctx.extension(), Some("archive" | "manifest")) {
        return false;
    }
    let path = ctx.rel_path.as_str().replace('\\', "/");
    if !path.starts_with("Content/Localization/") && !path.contains("/Content/Localization/") {
        return false;
    }
    let units = pairs.iter().copied().map(u16::from_le_bytes);
    let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>() else {
        return false;
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    root["FormatVersion"].is_u64()
        && root["Namespace"].is_string()
        && (root["Children"].is_array() || root["Subnamespaces"].is_array())
}

fn check_non_utf8(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(&ctx.bytes, true);
    let guessed = detector.guess(None, true);
    diags.push(
        Diagnostic::new(
            RULE_UTF8_ENCODING,
            LINTER_NAME,
            Severity::Error,
            format!(
                "text file is not valid UTF-8 (detected encoding: `{}`)",
                guessed.name()
            ),
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Hygiene)
        .with_hint(
            Hint::new(format!(
                "Convert this file from `{}` to UTF-8 (without BOM).",
                guessed.name()
            ))
            .with_steps([
                "Verify characters decode cleanly in your editor.",
                "Re-save with UTF-8 encoding and no BOM.",
            ]),
        ),
    );
}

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
    let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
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
    let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(end));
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

fn check_trailing_whitespace(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    // Markdown uses two trailing spaces for explicit line breaks; skip `.md` files.
    if ctx
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return;
    }
    let Some(text) = ctx.text() else { return };
    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let content = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() < content.len() {
            let span = Span::new(offset + trimmed.len(), offset + content.len());
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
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
        offset += raw_line.len();
    }
}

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

    use super::*;

    #[test]
    fn files_only_coverage_includes_cpp_headers() {
        let config = LintpileConfig::default();
        for path in ["a.h", "a.hh", "a.hpp", "a.hxx", "a.HXX"] {
            assert!(FilesLinter::new().expects_source(camino::Utf8Path::new(path), &config));
        }
        assert!(!FilesLinter::new().expects_source(camino::Utf8Path::new("a.uasset"), &config));
    }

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
    fn unreal_localization_encoding_is_format_specific() {
        let text = r#"{"FormatVersion":2,"Namespace":"","Subnamespaces":[{"Namespace":"🦊"}]}"#;
        let encode = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let bytes = encode(&format!("\u{feff}{text}"));
        let archive = "Content/Localization/Game/fr/Game.archive";
        let mut unpaired = bytes.clone();
        let surrogate = unpaired
            .windows(4)
            .position(|w| w == [0x3e, 0xd8, 0x8a, 0xdd])
            .unwrap();
        unpaired.drain(surrogate..surrogate + 2);
        let check = |path: &str, input: &[u8], config: &LintpileConfig| {
            let ctx = ctx_from(path, input);
            let diagnostics = FilesLinter::new().check_file(&ctx, config);
            assert!(diagnostics.iter().all(|d| d.fix.is_none()));
            diagnostics
                .into_iter()
                .map(|d| d.rule_id)
                .collect::<Vec<_>>()
        };
        let mut config = LintpileConfig::default();
        for path in [archive, "Plugins/P/Content/Localization/Game/Game.manifest"] {
            assert_eq!(check(path, &bytes, &config), Vec::<String>::new());
        }
        for (path, input) in [
            ("src/a.cpp", bytes.as_slice()),
            ("Other/Game.archive", &bytes),
            (archive, &unpaired),
            (archive, &bytes[..bytes.len() - 1]),
            (archive, &bytes[..bytes.len() - 2]),
            (archive, &encode("\u{feff}{}")),
        ] {
            assert_eq!(
                check(path, input, &config),
                [RULE_NO_BOM, RULE_UTF8_ENCODING]
            );
        }
        config.rules.insert(
            RULE_UTF8_ENCODING.into(),
            lintpile_core::RuleSeverityOverride::Error,
        );
        assert_eq!(check(archive, &bytes, &config), [RULE_UTF8_ENCODING]);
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
        let ws = WorkspaceContext::with_memory_fs(
            Utf8PathBuf::from("."),
            vec![
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("Source/Actor.h"),
                    rel_path: Utf8PathBuf::from("Source/Actor.h"),
                    is_binary: false,
                    size: 10,
                    metadata: FileMetadata::default(),
                },
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("Source/actor.h"),
                    rel_path: Utf8PathBuf::from("Source/actor.h"),
                    is_binary: false,
                    size: 10,
                    metadata: FileMetadata::default(),
                },
            ],
        );
        let diags = FilesLinter::new().check_workspace(&ws, &LintpileConfig::default());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, RULE_CROSS_PLATFORM_PATH);
        assert_eq!(diags[0].related.len(), 1);
    }
}
