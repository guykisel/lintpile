mod absolute_paths;
#[cfg(test)]
mod coverage_tests;
mod file_kind;
mod git_lfs;
mod git_text;
mod native;
mod nfc;
mod symlinks;

use file_kind::FileKind;
use std::collections::BTreeMap;

use lintpile_core::{
    Confidence, Diagnostic, FileContext, FileInput, Hint, Linter, LintpileConfig, Location,
    RuleCategory, RuleMetadata, Severity, Span, WorkspaceContext,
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
            && (matches!(
                path.extension().and_then(FileKind::from_extension),
                Some(FileKind::Text | FileKind::Script | FileKind::Shader)
            ) || lintpile_core::file_id::has_text_name(path))
    }

    fn file_input(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> FileInput {
        if self.expects_source(path, config) {
            FileInput::Text
        } else {
            native::encoding::required_input(path, config)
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
        rules.extend(native::encoding::rules());
        rules.extend(native::text::rules());
        rules.extend([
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
        rules.extend(native::metadata::rules());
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

        native::metadata::check(ctx, cfg, &mut diags);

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

        native::encoding::check(ctx, config, &mut diags);
        native::text::check(ctx, cfg, parse, &mut diags);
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
    use lintpile_core::{FileMetadata, FixSafety, TextEdit, WorkspaceFileSummary};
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
    fn markdown_requires_text_but_preserves_hard_breaks() {
        let cfg = LintpileConfig::default();
        for path in ["guide.MD", "guide.MarkDown", "guide.markdown.txt"] {
            let ctx = ctx_from(path, b"Line  \nnext\n");
            assert_eq!(FilesLinter.file_input(&ctx.rel_path, &cfg), FileInput::Text);
            let hits = FilesLinter.check_file(&ctx, &cfg);
            let spaces = Span::new(4, 6);
            let edits = [TextEdit {
                span: spaces,
                replacement: String::new(),
            }];
            let remove = [(spaces, Exact(FixSafety::Unsafe, &edits))];
            let expected = if path == "guide.markdown.txt" {
                &remove[..]
            } else {
                &[]
            };
            assert_proposals(&hits, path, RULE_NO_TRAILING_WHITESPACE, expected);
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
    fn pixel_role_does_not_hide_metadata() {
        let mut cfg = LintpileConfig::default();
        cfg.linters.files.max_file_size_bytes = Some(8);
        cfg.linters.files.max_path_length = 4;
        let hits = FilesLinter.check_file(&ctx_from("tile.ppm", b"P6\n2 1\n255\nAB \nCD"), &cfg);
        for expected in [RULE_MAX_FILE_SIZE, RULE_CROSS_PLATFORM_PATH] {
            assert!(hits.iter().any(|d| d.rule_id == expected));
        }
        assert!(hits.iter().all(|d| d.fix.is_none()));
    }

    #[test]
    fn raw_raster_blocks_hygiene_but_text_has_a_grouped_proposal() {
        let scan = |path, bytes| {
            FilesLinter::new().check_file(&ctx_from(path, bytes), &LintpileConfig::default())
        };
        for data in [b"P6\n2 1\n255\n\0B\r\nCD", b"P6\n2 1\n255\nAB\r\nCD"] {
            let raster = scan("tile.dat", data);
            for rule in [RULE_LINE_ENDINGS, RULE_FINAL_NEWLINE] {
                assert_proposals(&raster, "tile.dat", rule, &[]);
            }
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
            let diags = FilesLinter::new().check_file(
                &ctx_from("file.txt", text.as_bytes()),
                &LintpileConfig::default(),
            );
            assert_eq!(
                diags
                    .iter()
                    .filter(|d| d.rule_id == RULE_NO_MERGE_CONFLICTS)
                    .count(),
                expected
            );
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
