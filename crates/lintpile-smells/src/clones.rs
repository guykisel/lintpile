use std::collections::BTreeMap;

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Confidence, Diagnostic, Hint, LineCol, LintpileConfig, Location, RuleCategory, RuleMetadata,
    Severity, StructuralSmellsConfig, WorkspaceAnalysis, WorkspaceContext, WorkspaceFileSummary,
};

use crate::LINTER_NAME;

pub const RULE_DUPLICATE_CODE_CLONE: &str = "smells/duplicate-code-clone";

const MAX_CLONE_BYTES: usize = 512 * 1024;

const CONTROL_FLOW_KEYWORDS: &[&str] = &[
    "if", "else", "for", "while", "loop", "match", "switch", "return", "try", "except", "catch",
    "throw", "await",
];

const ALL_KEYWORDS: &[&str] = &[
    "fn",
    "pub",
    "let",
    "mut",
    "if",
    "else",
    "for",
    "while",
    "loop",
    "match",
    "return",
    "struct",
    "enum",
    "impl",
    "trait",
    "use",
    "def",
    "class",
    "try",
    "except",
    "catch",
    "switch",
    "case",
    "break",
    "continue",
    "async",
    "await",
    "function",
    "const",
    "var",
    "void",
    "int",
    "bool",
    "float",
    "double",
    "public",
    "private",
    "protected",
    "static",
    "virtual",
    "override",
    "new",
    "throw",
    "import",
    "from",
    "with",
    "in",
    "of",
    "true",
    "false",
    "null",
    "None",
    "self",
    "this",
];

pub fn clone_rule_metadata() -> RuleMetadata {
    RuleMetadata {
        id: RULE_DUPLICATE_CODE_CLONE.to_string(),
        linter: LINTER_NAME.to_string(),
        name: "Copy-paste code clone detected (Winnowing)".to_string(),
        description: "Detects Type-1/Type-2 copy-paste code clones across workspace files using Schleimer et al. Winnowing over normalized token streams.".to_string(),
        default_severity: Severity::Hint,
        category: RuleCategory::Smell,
        confidence: Confidence::Medium,
        fixable: false,
        tags: vec![
            "ai-smells".into(),
            "clones".into(),
            "duplication".into(),
            "multi-language".into(),
        ],
        requires: BTreeMap::new(),
        maturity: lintpile_core::RuleMaturity::Unassessed,
        docs_url: None,
    }
}

#[derive(Debug, Clone)]
struct Token {
    norm: String,
    line: usize,
    is_control_flow: bool,
}

#[derive(Debug, Clone)]
struct Occurrence {
    path: Utf8PathBuf,
    line: usize,
}

fn enabled(cfg: &StructuralSmellsConfig) -> bool {
    cfg.enabled && cfg.detect_clones && cfg.clone_min_tokens >= 10
}

pub(super) fn active(config: &LintpileConfig) -> bool {
    config.linters.yaml.enabled
        && enabled(&config.linters.yaml.smells)
        && config
            .effective_severity(RULE_DUPLICATE_CODE_CLONE, Severity::Hint)
            .is_some()
}

#[derive(PartialEq, Eq)]
enum Candidate {
    Unrelated,
    OverLimit,
    Read,
}

fn classify(file: &WorkspaceFileSummary) -> Candidate {
    if file.is_binary
        || !file.rel_path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("as")
                || lintpile_core::file_id::SourceSuffix::from_extension(ext).is_some()
        })
    {
        Candidate::Unrelated
    } else if file.size > MAX_CLONE_BYTES {
        Candidate::OverLimit
    } else {
        Candidate::Read
    }
}

pub(super) fn exclusions(
    file: &WorkspaceFileSummary,
    config: &LintpileConfig,
) -> &'static [&'static str] {
    if classify(file) == Candidate::OverLimit && active(config) {
        &[RULE_DUPLICATE_CODE_CLONE]
    } else {
        &[]
    }
}

/// Runs Winnowing (Schleimer, Wilkerson & Aiken 2003) over normalized token shingles across
/// workspace source files to detect Type-1 (exact) and Type-2 (renamed-identifier) copy-paste clones.
pub fn detect_workspace_clones(
    ctx: &WorkspaceContext,
    cfg: &StructuralSmellsConfig,
) -> Vec<Diagnostic> {
    if !enabled(cfg) {
        return Vec::new();
    }
    analyze(ctx, cfg).diagnostics
}

pub(super) fn analyze(ctx: &WorkspaceContext, cfg: &StructuralSmellsConfig) -> WorkspaceAnalysis {
    let k = cfg.clone_min_tokens;
    let window = 8usize;
    let mut index: BTreeMap<u64, Occurrence> = BTreeMap::new();
    let mut reported_pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut result = WorkspaceAnalysis::default();

    for file in &ctx.files {
        if classify(file) != Candidate::Read {
            continue;
        }
        let Some(text) = result.require(
            &file.rel_path,
            "smells/clone-source/v1",
            read_clone_candidate(ctx, file),
        ) else {
            continue;
        };
        if super::is_xml_tsx(&file.rel_path, &text) {
            continue;
        }
        let tokens = tokenize_normalized(&text);
        if tokens.len() < k {
            continue;
        }
        record_file_clones(
            &file.rel_path,
            &tokens,
            k,
            window,
            &mut index,
            &mut reported_pairs,
            &mut result.diagnostics,
        );
    }

    result
}

fn read_clone_candidate(ctx: &WorkspaceContext, file: &WorkspaceFileSummary) -> Option<String> {
    // Clone matching is lexical: unlike graph text, UTF-8 with a late NUL
    // is still usable. Never follow links or accept a truncated candidate.
    let bytes = ctx.read_bounded_bytes(file, MAX_CLONE_BYTES as u64).ok()?;
    String::from_utf8(bytes).ok()
}

fn record_file_clones(
    rel_path: &Utf8Path,
    tokens: &[Token],
    k: usize,
    window: usize,
    index: &mut BTreeMap<u64, Occurrence>,
    reported_pairs: &mut BTreeMap<(String, String), usize>,
    diags: &mut Vec<Diagnostic>,
) {
    for (fp, line) in winnow_fingerprints(tokens, k, window) {
        let Some(first) = index.get(&fp) else {
            index.insert(
                fp,
                Occurrence {
                    path: rel_path.to_path_buf(),
                    line,
                },
            );
            continue;
        };
        if first.path == rel_path && first.line.abs_diff(line) < 15 {
            continue;
        }
        let pair_key = (first.path.to_string(), rel_path.to_string());
        let count = reported_pairs.entry(pair_key).or_insert(0);
        *count += 1;
        if *count == 1 {
            diags.push(build_clone_diagnostic(rel_path, line, first, k));
        }
    }
}

fn build_clone_diagnostic(
    rel_path: &Utf8Path,
    line: usize,
    first: &Occurrence,
    k: usize,
) -> Diagnostic {
    let mut loc = Location::file(rel_path.to_path_buf());
    loc.line_col = Some(LineCol { line, column: 1 });
    let mut orig_loc = Location::file(first.path.clone());
    orig_loc.line_col = Some(LineCol {
        line: first.line,
        column: 1,
    });
    Diagnostic::new(
        RULE_DUPLICATE_CODE_CLONE,
        LINTER_NAME,
        Severity::Hint,
        format!(
            "suspected copy-paste code clone ({k}+ normalized tokens) matching `{}:{}`",
            first.path, first.line
        ),
        loc,
    )
    .with_category(RuleCategory::Smell)
    .with_confidence(Confidence::Medium)
    .with_related(orig_loc, "original matching code block")
    .with_hint(
        Hint::new(
            "Consider extracting shared logic into a reusable helper function or shared module instead of duplicating blocks.",
        )
        .with_steps([
            "Compare both blocks to see if the logic genuinely represents the same abstraction.",
            "Extract a parameterized helper if they should evolve together.",
        ]),
    )
}

/// Normalizes source text into structural tokens while skipping comments and multi-line import blocks.
fn tokenize_normalized(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut in_import_block = false;

    // lintpile-ignore-next-line[project/physical-line-syntax]: Clone windows are defined in physical lines.
    for (idx, raw_line) in text.lines().enumerate() {
        let trimmed = raw_line.trim();
        if in_import_block {
            if trimmed.contains(';') || trimmed.contains(')') {
                in_import_block = false;
            }
            continue;
        }
        if is_import_start(trimmed) {
            if !trimmed.contains(';') && (trimmed.contains('{') || trimmed.contains('(')) {
                in_import_block = true;
            }
            continue;
        }
        if is_comment_or_blank(trimmed) {
            continue;
        }
        tokenize_line(trimmed, idx + 1, &mut tokens);
    }
    tokens
}

fn is_comment_or_blank(trimmed: &str) -> bool {
    trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("--")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
}

fn is_import_start(trimmed: &str) -> bool {
    trimmed.starts_with("use ")
        || trimmed.starts_with("pub use ")
        || trimmed.starts_with("import ")
        || trimmed.starts_with("from ")
        || trimmed.starts_with("using ")
        || trimmed.starts_with("#include")
}

fn tokenize_line(trimmed: &str, line: usize, out: &mut Vec<Token>) {
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some((next_i, tok)) = scan_next_token(trimmed, bytes, i, line) else {
            break;
        };
        if let Some(t) = tok {
            out.push(t);
        }
        i = next_i;
    }
}

fn scan_next_token(
    trimmed: &str,
    bytes: &[u8],
    i: usize,
    line: usize,
) -> Option<(usize, Option<Token>)> {
    let b = bytes[i];
    if b.is_ascii_whitespace() {
        return Some((i + 1, None));
    }
    if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
        return None;
    }
    if b == b'"' || b == b'\'' {
        return Some((skip_quoted(bytes, i), Some(simple_token("$STR", line))));
    }
    if b.is_ascii_digit() {
        return Some((skip_number(bytes, i), Some(simple_token("$NUM", line))));
    }
    if b.is_ascii_alphabetic() || b == b'_' {
        let (next_i, tok) = scan_identifier(trimmed, bytes, i, line);
        return Some((next_i, Some(tok)));
    }
    Some((i + 1, Some(simple_token(&(b as char).to_string(), line))))
}

fn simple_token(norm: &str, line: usize) -> Token {
    Token {
        norm: norm.to_string(),
        line,
        is_control_flow: false,
    }
}

fn skip_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    i
}

fn skip_number(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
        i += 1;
    }
    i
}

fn scan_identifier(trimmed: &str, bytes: &[u8], start: usize, line: usize) -> (usize, Token) {
    let mut i = start;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    let word = &trimmed[start..i];
    let is_control_flow = CONTROL_FLOW_KEYWORDS.contains(&word);
    let norm = if ALL_KEYWORDS.contains(&word) {
        word.to_string()
    } else {
        "$ID".to_string()
    };
    (
        i,
        Token {
            norm,
            line,
            is_control_flow,
        },
    )
}

/// Computes Winnowing local minimum fingerprints over k-token shingles in O(N) time
/// using a polynomial rolling hash (Rabin-Karp over 2^64).
///
/// Only shingles containing at least 3 control-flow keywords are indexed so declarative
/// data arrays, struct literals, and metadata tables never trigger false-positive clones.
// rule-source: smells/duplicate-code-clone winnowing
fn winnow_fingerprints(tokens: &[Token], k: usize, window: usize) -> Vec<(u64, usize)> {
    const BASE: u64 = 1_000_003;
    const MIN_CONTROL_FLOW_PER_SHINGLE: usize = 3;

    if tokens.len() < k {
        return Vec::new();
    }

    let tok_hashes: Vec<u64> = tokens.iter().map(|t| fnv1a_64(t.norm.as_bytes())).collect();
    let shingle_count = tokens.len() - k + 1;
    let mut shingle_hashes: Vec<(u64, usize)> = Vec::with_capacity(shingle_count);

    let mut pow_k: u64 = 1;
    let mut rolling: u64 = 0;
    let mut cf_count: usize = 0;
    for idx in 0..k {
        rolling = rolling.wrapping_mul(BASE).wrapping_add(tok_hashes[idx]);
        pow_k = pow_k.wrapping_mul(BASE);
        if tokens[idx].is_control_flow {
            cf_count += 1;
        }
    }
    if cf_count >= MIN_CONTROL_FLOW_PER_SHINGLE {
        shingle_hashes.push((rolling, tokens[0].line));
    }

    for start in 1..shingle_count {
        let outgoing = tok_hashes[start - 1].wrapping_mul(pow_k);
        rolling = rolling
            .wrapping_mul(BASE)
            .wrapping_add(tok_hashes[start + k - 1])
            .wrapping_sub(outgoing);
        if tokens[start - 1].is_control_flow {
            cf_count -= 1;
        }
        if tokens[start + k - 1].is_control_flow {
            cf_count += 1;
        }
        if cf_count >= MIN_CONTROL_FLOW_PER_SHINGLE {
            shingle_hashes.push((rolling, tokens[start].line));
        }
    }

    if shingle_hashes.is_empty() {
        return Vec::new();
    }

    select_window_minima(&shingle_hashes, window)
}

fn select_window_minima(shingle_hashes: &[(u64, usize)], window: usize) -> Vec<(u64, usize)> {
    let w = window.max(1).min(shingle_hashes.len());
    let mut selected = Vec::new();
    let mut last_min_idx: Option<usize> = None;

    for win_start in 0..=(shingle_hashes.len() - w) {
        let mut min_idx = win_start;
        for idx in (win_start + 1)..(win_start + w) {
            if shingle_hashes[idx].0 <= shingle_hashes[min_idx].0 {
                min_idx = idx;
            }
        }
        if last_min_idx != Some(min_idx) {
            selected.push(shingle_hashes[min_idx]);
            last_min_idx = Some(min_idx);
        }
    }
    selected
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut state: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        state ^= u64::from(b);
        state = state.wrapping_mul(0x0100_0000_01b3);
    }
    state
}

#[cfg(test)]
mod tests {
    use lintpile_core::Inventory;
    use lintpile_test_support::workspace;

    use super::*;

    #[test]
    fn winnowing_detects_type2_renamed_variable_clones() {
        let block_a = "\
fn process_alpha(items: &[i32]) -> i32 {
    let mut acc = 0;
    for item in items {
        if *item > 0 {
            acc += *item * 2;
        } else if *item < -10 {
            acc -= *item;
        } else {
            acc += 1;
        }
    }
    acc
}
";
        let block_b = "\
fn process_beta(values: &[i32]) -> i32 {
    let mut total = 0;
    for val in values {
        if *val > 0 {
            total += *val * 2;
        } else if *val < -10 {
            total -= *val;
        } else {
            total += 1;
        }
    }
    total
}
";
        let ws = workspace([
            ("src/a.rs", block_a.as_bytes().to_vec()),
            ("src/b.rs", block_b.as_bytes().to_vec()),
        ]);
        let cfg = StructuralSmellsConfig {
            clone_min_tokens: 25,
            ..StructuralSmellsConfig::default()
        };
        let diags = detect_workspace_clones(&ws, &cfg);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, RULE_DUPLICATE_CODE_CLONE);
        assert_eq!(diags[0].related.len(), 1);
    }

    #[test]
    fn clone_demand_controls_bounded_reads() {
        use lintpile_core::{Linter, RuleSeverityOverride};
        let pack = crate::SmellsLinter::load_with_builtins(Utf8Path::new("."), false, &[]).unwrap();
        let body = "frame = ticks / (speed if active else 1)\n"
            .repeat(12)
            .into_bytes();
        for (level, switch, expected) in [
            (RuleSeverityOverride::Off, true, 0),
            (RuleSeverityOverride::Hint, false, 0),
            (RuleSeverityOverride::Hint, true, 1),
        ] {
            let mut ctx = workspace([("A.py", body.clone()), ("B.py", body.clone())]);
            let reads = lintpile_test_support::PrefixReads::record(&mut ctx);
            let mut cfg = LintpileConfig::default();
            cfg.linters.yaml.smells.detect_clones = switch;
            cfg.rules.insert(RULE_DUPLICATE_CODE_CLONE.into(), level);
            let result = pack.analyze_workspace(&ctx, &cfg);
            assert_eq!(result.inventory, Inventory::Complete);
            assert_eq!(result.diagnostics.len(), expected);
            assert_eq!(reads.count("A.py"), expected);
            assert_eq!(reads.count("B.py"), expected);
        }
    }

    #[test]
    fn unavailable_candidates_keep_independent_hits_but_not_complete_coverage() {
        use lintpile_core::Linter;

        let pack = crate::SmellsLinter::load_with_builtins(Utf8Path::new("."), false, &[]).unwrap();
        let body = "frame = ticks / (speed if active else 1)\n".repeat(12);
        // The file classifier admits a late NUL. A graph text reader would
        // discard this copy, even though the clone tokens precede the comment.
        let padded = format!("{body}#{}\0\n", "x".repeat(1024));
        let mut ctx = workspace([
            ("A.py", padded.into_bytes()),
            ("B.py", body.into_bytes()),
            ("map.tsx", b"<?xml version='1.0'?><tileset/>".to_vec()),
        ]);
        let mut cfg = LintpileConfig::default();
        let intact = pack.analyze_workspace(&ctx, &cfg);
        assert_eq!(intact.inventory, Inventory::Complete);
        assert_eq!(intact.diagnostics.len(), 1);
        let last = ctx.files.last().unwrap().clone();
        let mut missing = last.clone();
        missing.rel_path = "missing.py".into();
        let mut link = last.clone();
        link.metadata.is_symlink = true;
        let mut changed = last;
        changed.size -= 1;
        changed.metadata.size -= 1;
        for unavailable in [link, changed, missing] {
            *ctx.files.last_mut().unwrap() = unavailable;
            let partial = pack.analyze_workspace(&ctx, &cfg);
            assert_eq!(partial.inventory, Inventory::Partial);
            assert!(!partial.input_gaps.is_empty());
            assert_eq!(partial.diagnostics, intact.diagnostics);
        }
        cfg.linters.yaml.smells.detect_clones = false;
        let disabled = pack.analyze_workspace(&ctx, &cfg);
        assert_eq!(disabled.inventory, Inventory::Complete);
        assert_eq!(disabled.diagnostics, Vec::new());
    }

    #[test]
    fn ignores_pure_literal_constant_arrays() {
        let arr_a = "const A: &[&str] = &[\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\", \"j\", \"k\", \"l\"];\n";
        let arr_b = "const B: &[&str] = &[\"1\", \"2\", \"3\", \"4\", \"5\", \"6\", \"7\", \"8\", \"9\", \"0\", \"x\", \"y\"];\n";
        let ws = workspace([
            ("src/a.rs", arr_a.as_bytes().to_vec()),
            ("src/b.rs", arr_b.as_bytes().to_vec()),
        ]);
        let cfg = StructuralSmellsConfig {
            clone_min_tokens: 15,
            ..StructuralSmellsConfig::default()
        };
        assert_eq!(detect_workspace_clones(&ws, &cfg), Vec::new());
    }
}
