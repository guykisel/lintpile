//! Private file rules grouped by the evidence they can consume. Each list drives
//! both registration and execution; no catalog construction on the hot path.
mod declaration;
pub(super) mod text;

use camino::Utf8Path;
use lintpile_core::{
    Diagnostic, FileContext, FileInput, FileMetadata, FilesLinterConfig, Fix, FixSafety, Hint,
    LintpileConfig, RuleCategory, RuleMetadata, Severity, Span, TextEdit,
};
use serde_json::Value;

use crate::{RULE_MAX_FILE_SIZE, RULE_NO_BOM, RULE_UTF8_ENCODING};
use declaration::{Report, Rule};

type MetadataCheck = fn(&FileMetadata, &FilesLinterConfig, Report) -> Option<Diagnostic>;

const METADATA: &[Rule<MetadataCheck>] = &[Rule {
    id: RULE_MAX_FILE_SIZE,
    name: "Maximum file size limit",
    description: "Flags oversized files that should be tracked in Git LFS, Perforce typemap, or external asset storage.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: false,
    tags: &["files", "vcs", "performance"],
    check: check_size,
}];

pub(super) fn metadata_rules() -> impl Iterator<Item = RuleMetadata> {
    METADATA.iter().map(Rule::metadata)
}

pub(super) fn check_metadata(
    ctx: &FileContext,
    cfg: &FilesLinterConfig,
    out: &mut Vec<Diagnostic>,
) {
    out.extend(
        METADATA
            .iter()
            .filter_map(|rule| (rule.check)(&ctx.metadata, cfg, rule.report(ctx))),
    );
}

// rule-source: files/max-file-size limit
fn check_size(file: &FileMetadata, cfg: &FilesLinterConfig, report: Report) -> Option<Diagnostic> {
    let limit = cfg.max_file_size_bytes?;
    if file.size <= limit {
        return None;
    }
    let message = format!(
        "file size ({} bytes) exceeds configured limit ({limit} bytes)",
        file.size
    );
    let hint = Hint::new(
        "Store large binary/media files in Git LFS, Perforce binary typemap, or external artifact storage.",
    )
    .with_steps([
        "Verify whether this large file belongs in source control.",
        "If required, track it with Git LFS or increase `linters.files.max_file_size_bytes` in `lintpile.toml`.",
    ]);
    Some(report.file(message).with_hint(hint))
}

struct EncodingCheck {
    enabled: fn(&FilesLinterConfig) -> bool,
    evaluate: fn(Encoding, Report) -> Option<Diagnostic>,
}

#[derive(Clone, Copy)]
struct Encoding<'a> {
    bytes: &'a [u8],
    decoded: bool,
}

const ENCODING: &[Rule<EncodingCheck>] = &[
    Rule {
        id: RULE_NO_BOM,
        name: "Forbid Byte Order Mark (BOM)",
        description: "Detects UTF-8 and UTF-16 BOM headers. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
        severity: Severity::Warning,
        category: RuleCategory::Hygiene,
        fixable: true,
        tags: &["files", "encoding", "cross-platform"],
        check: EncodingCheck {
            enabled: |cfg| cfg.forbid_bom,
            evaluate: check_bom,
        },
    },
    Rule {
        id: RULE_UTF8_ENCODING,
        name: "Require valid UTF-8 text encoding",
        description: "Detects non-UTF-8 text. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
        severity: Severity::Error,
        category: RuleCategory::Hygiene,
        fixable: false,
        tags: &["files", "encoding"],
        check: EncodingCheck {
            enabled: |cfg| cfg.check_utf8,
            evaluate: check_non_utf8,
        },
    },
];

pub(super) fn encoding_rules() -> impl Iterator<Item = RuleMetadata> {
    ENCODING.iter().map(Rule::metadata)
}

fn selected(config: &LintpileConfig) -> impl Iterator<Item = &'static Rule<EncodingCheck>> + '_ {
    ENCODING
        .iter()
        .filter(|rule| (rule.check.enabled)(&config.linters.files))
}

// Ordinary source has a stronger text requirement. Other non-binary inputs
// can be checked opportunistically; only localization requires bytes even
// when classified as binary. A missing input is counted by the engine.
pub(super) fn encoding_input(path: &Utf8Path, config: &LintpileConfig) -> FileInput {
    if config.linters.files.enabled
        && is_localization_path(path)
        && selected(config).any(|rule| config.effective_severity(rule.id, rule.severity).is_some())
    {
        FileInput::Bytes
    } else {
        FileInput::Metadata
    }
}

pub(super) fn check_encoding(
    ctx: &FileContext,
    config: &LintpileConfig,
    out: &mut Vec<Diagnostic>,
) {
    if ctx.bytes.is_empty()
        || (ctx.is_binary && encoding_input(&ctx.rel_path, config) != FileInput::Bytes)
    {
        return;
    }
    let input = Encoding {
        bytes: &ctx.bytes,
        decoded: ctx.text().is_some(),
    };
    // Recognize the envelope once per pass. Explicit overrides are per rule;
    // the engine still applies severity and suppression to raw findings.
    let localization = is_utf16_unreal_localization(ctx);
    out.extend(
        selected(config)
            .filter(|rule| !localization || config.rules.contains_key(rule.id))
            .filter_map(|rule| (rule.check.evaluate)(input, rule.report(ctx))),
    );
}

fn is_localization_path(path: &Utf8Path) -> bool {
    if !matches!(path.extension(), Some("archive" | "manifest")) {
        return false;
    }
    let path = path.as_str().replace('\\', "/");
    path.starts_with("Content/Localization/") || path.contains("/Content/Localization/")
}

// Recognize the envelope, not the validity of translations or the engine version.
// Do not substitute decoded text into FileContext: offsets refer to original bytes.
fn is_utf16_unreal_localization(ctx: &FileContext) -> bool {
    let Some(bytes) = ctx.bytes.strip_prefix(&[0xff, 0xfe]) else {
        return false;
    };
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() || !is_localization_path(&ctx.rel_path) {
        return false;
    }
    let units = pairs.iter().copied().map(u16::from_le_bytes);
    let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>() else {
        return false;
    };
    let Ok(root) = lintpile_core::json::Object::parse(&text) else {
        return false;
    };
    root.member("FormatVersion")
        .unique()
        .is_some_and(Value::is_u64)
        && root
            .member("Namespace")
            .unique()
            .is_some_and(Value::is_string)
        && ["Children", "Subnamespaces"]
            .iter()
            .any(|name| root.member(name).unique().is_some_and(Value::is_array))
}

// Any path may be consumed as exact bytes. Removing a BOM is not a safe edit.
// rule-source: files/no-bom bytes
fn check_bom(input: Encoding, report: Report) -> Option<Diagnostic> {
    if input.bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let span = Span::new(0, 3);
        return Some(
            report
                .at(span, "file starts with a UTF-8 Byte Order Mark (BOM)")
                .with_fix(Fix {
                    message: "Remove UTF-8 BOM".to_string(),
                    safety: FixSafety::Unsafe,
                    edits: vec![TextEdit {
                        span,
                        replacement: String::new(),
                    }],
                }),
        );
    }
    if input.bytes.starts_with(&[0xFF, 0xFE]) || input.bytes.starts_with(&[0xFE, 0xFF]) {
        let mut hit = report.file("file starts with a UTF-16 Byte Order Mark (BOM)");
        hit.severity = Severity::Error;
        return Some(hit.with_hint(Hint::new(
            "Re-save this file as UTF-8 without BOM so cross-platform tools and compilers read it consistently.",
        )));
    }
    None
}

// rule-source: files/utf8-encoding bytes
fn check_non_utf8(input: Encoding, report: Report) -> Option<Diagnostic> {
    if input.decoded {
        return None;
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(input.bytes, true);
    let guessed = detector.guess(None, true);
    Some(
        report
            .file(format!(
                "text file is not valid UTF-8 (detected encoding: `{}`)",
                guessed.name()
            ))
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
    )
}
