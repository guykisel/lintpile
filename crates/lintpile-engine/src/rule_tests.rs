use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use anyhow::{Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{collect_files_recursive, FileContext, FileMetadata, Linter, LintpileConfig};

use crate::autofix::{converge_file_fixes, DEFAULT_MAX_FIX_PASSES};

type Registry = BTreeMap<String, lintpile_core::rule::RuleRegistration>;

mod audit;
mod evidence;
mod exact;
#[cfg(test)]
mod target_tests;
mod targets;
pub use audit::{
    audit_registered, audit_rule_dirs, audit_rules, audit_with_exclusions, AuditReport,
};
pub use evidence::{registered_details, run_inline_rule_dirs_detailed, DetailedReport};
use evidence::{Capture, Evidence, Lines, Observed};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Mismatch {
    UnexpectedHit { rule_id: String },
    MissingHit { rule_id: String, found: Vec<String> },
}

/// A single assertion failure discovered while running inline `ruleid:` / `ok:` or `.fixed` tests.
#[derive(Debug, Clone, Serialize)]
pub struct RuleTestFailure {
    #[serde(serialize_with = "serialize_fixture")]
    pub fixture: Utf8PathBuf,
    pub line: Option<usize>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mismatch: Option<Mismatch>,
}

fn serialize_fixture<S: serde::Serializer>(
    path: &Utf8Path,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.as_str().replace('\\', "/"))
}

/// Summary report produced by `run_inline_rule_tests`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RuleTestReport {
    pub files_tested: usize,
    pub assertions_checked: usize,
    pub fixed_files_checked: usize,
    pub unchanged_files_checked: usize,
    pub failures: Vec<RuleTestFailure>,
}

impl RuleTestReport {
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Runs Semgrep-style inline rule tests (`ruleid: <id>` and `ok: <id>`) and optional
/// `.fixed.<ext>` autofix golden checks for all fixture files under `test_dir`.
///
/// Directive syntax (placed inside any language's comment syntax):
/// - `ruleid: rule/a, rule/b` — asserts those rule IDs fire on the next non-directive line.
/// - `ok: rule/a` — asserts `rule/a` does NOT fire on the next non-directive line.
///
/// Companion `.fixed` convention:
/// - For fixture `foo.rs`, if `foo.fixed.rs` exists alongside it, runs safe autofix
///   convergence and requires a change matching `foo.fixed.rs` exactly.
/// - `foo.unchanged.rs` requires the input and safe output to match it exactly.
pub fn run_inline_rule_tests(
    test_dir: &Utf8Path,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Result<RuleTestReport> {
    run_suite(
        &[test_dir],
        linters,
        config,
        &lintpile_core::rule::rule_registrations(linters)?,
        &mut Capture::Summary,
    )
}

/// Check multiple packs, keeping each fixture path relative to its own pack root.
pub fn run_inline_rule_dirs(
    dirs: &[Utf8PathBuf],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Result<RuleTestReport> {
    run_suite(
        dirs,
        linters,
        config,
        &lintpile_core::rule::rule_registrations(linters)?,
        &mut Capture::Summary,
    )
}

/// Test the same scope and owners used by the configured command.
pub fn test_registered(
    dirs: &[Utf8PathBuf],
    packs: &lintpile_core::rule::RegisteredPacks,
    config: &LintpileConfig,
) -> Result<RuleTestReport> {
    run_suite(
        dirs,
        packs.linters(),
        config,
        packs.catalog(),
        &mut Capture::Summary,
    )
}

fn run_suite(
    dirs: &[impl AsRef<Utf8Path>],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    registered: &Registry,
    capture: &mut Capture<'_>,
) -> Result<RuleTestReport> {
    let bound = config.for_rules(registered.values().map(|r| &r.metadata))?;
    let config = bound.as_ref();
    let mut report = RuleTestReport::default();

    for dir in dirs {
        let test_dir = dir.as_ref();
        let before = report.files_tested;
        anyhow::ensure!(
            test_dir.is_dir(),
            "missing rule fixture directory {test_dir}"
        );

        let failures_before = report.failures.len();
        let fixtures = fixture_inventory(test_dir)?;
        for abs_path in &fixtures {
            // Paired companions are checked with their input. Inspect orphan
            // candidates too: a rule file can itself be named *.fixed.yaml.
            if companion_input(abs_path).is_some_and(|input| {
                fixtures.binary_search(&input).is_ok() && companion_input(&input).is_none()
            }) {
                continue;
            }
            run_single_fixture(
                test_dir,
                abs_path,
                linters,
                config,
                registered,
                &mut report,
                capture,
            )?;
        }

        anyhow::ensure!(
            matches!(capture, Capture::Audit { .. })
                || report.files_tested > before
                || report.failures.len() > failures_before,
            "no rule fixtures found in {test_dir}"
        );
    }
    Ok(report)
}

fn run_single_fixture(
    test_dir: &Utf8Path,
    abs_path: &Utf8Path,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    registered: &Registry,
    report: &mut RuleTestReport,
    capture: &mut Capture<'_>,
) -> Result<()> {
    let rel_path = abs_path
        .strip_prefix(test_dir)
        .map_or_else(|_| abs_path.to_path_buf(), Utf8Path::to_path_buf);

    let bytes = fs::read(abs_path)
        .with_context(|| format!("failed to read rule test fixture `{abs_path}`"))?;
    let text = String::from_utf8(bytes.clone())
        .with_context(|| format!("fixture `{abs_path}` is not valid UTF-8"))?;

    if linters
        .iter()
        .any(|pack| pack.is_rule_definition(&rel_path, &text))
    {
        return Ok(());
    }
    if let Some(input) = companion_input(&rel_path) {
        report.failures.push(RuleTestFailure {
            mismatch: None,
            fixture: rel_path,
            line: None,
            message: format!("Missing input fixture `{input}` for companion"),
        });
        return Ok(());
    }
    let mut expectations = parse_expectations(&text);
    let fixed = companion_path(abs_path, "fixed").filter(|p| p.is_file());
    let unchanged = companion_path(abs_path, "unchanged").filter(|p| p.is_file());
    if expectations.ruleid.is_empty()
        && expectations.ok.is_empty()
        && expectations.exact.is_empty()
        && fixed.is_none()
        && unchanged.is_none()
    {
        return Ok(());
    }
    report.files_tested += 1;
    let golden = match (fixed, unchanged) {
        (Some(_), Some(_)) => {
            report.failures.push(RuleTestFailure {
                mismatch: None,
                fixture: rel_path,
                line: None,
                message: "Choose either .fixed or .unchanged for a fixture".into(),
            });
            return Ok(());
        }
        (Some(path), None) => Some((path, true)),
        (None, Some(path)) => Some((path, false)),
        _ => None,
    };

    let effective_cfg = expectations.targets.apply(config);
    let ctx = FileContext::from_bytes(abs_path.to_path_buf(), rel_path.clone(), bytes);
    let observed = observe(
        &ctx,
        linters,
        &effective_cfg,
        report,
        &mut expectations.exact,
        capture,
    );
    let verified_exact = std::mem::take(&mut expectations.exact).verify(&rel_path, report);
    verify_prefilters(
        &ctx,
        &text,
        &expectations.targets,
        linters,
        &effective_cfg,
        report,
    );

    verify_ruleid_assertions(
        &rel_path,
        &expectations,
        &observed.lines,
        registered,
        report,
    );
    verify_ok_assertions(
        &rel_path,
        &expectations,
        &observed.lines,
        registered,
        report,
    );

    if let Some((path, expect_change)) = golden {
        verify_golden(&ctx, &path, expect_change, linters, &effective_cfg, report)?;
    }
    if !report.passed() {
        capture.discard_exclusions();
    }
    capture.finish(
        ctx,
        effective_cfg,
        Evidence {
            expected: expectations,
            verified_exact,
            observed,
        },
    )
}

// Ignore one UTF-8 signature only for directive recognition. Keep the original
// lines for source spans, annotation masking and byte-for-byte golden checks.
fn directive_line(index: usize, line: &str) -> &str {
    if index == 0 {
        line.strip_prefix('\u{feff}').unwrap_or(line)
    } else {
        line
    }
}

fn mask_annotations(text: &str, targets: &targets::Header) -> Vec<u8> {
    let mut masked = Vec::with_capacity(text.len());
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let trimmed = directive_line(index, line).trim_start();
        let annotation = ["//", "#", "--", "/*"].iter().find_map(|prefix| {
            let body = trimmed.strip_prefix(prefix)?.trim_start();
            (targets.is_target(index)
                || ["ruleid:", "ok:", exact::MARKER]
                    .iter()
                    .any(|marker| body.contains(marker)))
            .then_some(body)
        });
        let mut bytes = line.as_bytes().to_vec();
        if let Some(body) = annotation {
            let start = line.len() - body.len();
            let end = start + body.split("*/").next().unwrap_or(body).trim_end().len();
            bytes[start..end].fill(b' ');
        }
        masked.extend(bytes);
    }
    masked
}

/// Compare identical inputs in both modes. Mask annotation text so a rule ID
/// cannot supply its own literal trigger. Keep byte offsets and line endings.
fn verify_prefilters(
    ctx: &FileContext,
    text: &str,
    targets: &targets::Header,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    report: &mut RuleTestReport,
) {
    let masked = mask_annotations(text, targets);
    let input = FileContext::from_bytes(ctx.abs_path.clone(), ctx.rel_path.clone(), masked);
    for linter in linters {
        let Some(reference) = linter.check_file_unfiltered(&input, config) else {
            continue;
        };
        let optimized = linter.check_file(&input, config);
        if optimized == reference {
            continue;
        }
        let mismatch = reference
            .iter()
            .zip(&optimized)
            .take_while(|(a, b)| a == b)
            .count();
        if let Some(diag) = reference.get(mismatch).or_else(|| optimized.get(mismatch)) {
            report.failures.push(RuleTestFailure {
                mismatch: None,
                fixture: ctx.rel_path.clone(),
                line: diag.location.line_col.map(|lc| lc.line),
                message: format!("prefilter changed diagnostics for {} with fixture annotations masked. Check literal triggers.", diag.rule_id),
            });
        }
    }
}

fn invalid_text_span(
    ctx: &FileContext,
    location: &lintpile_core::Location,
) -> Option<lintpile_core::Span> {
    let text = ctx.text()?;
    let span = location.span?;
    (location.path == ctx.rel_path && text.get(span.start..span.end).is_none()).then_some(span)
}

fn observe(
    ctx: &FileContext,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    report: &mut RuleTestReport,
    exact: &mut exact::Exact,
    capture: &Capture<'_>,
) -> Observed {
    let mut observed = Observed::default();
    for linter in linters {
        for diag in linter.check_file(ctx, config) {
            exact.record(&ctx.rel_path, &diag);
            let mut check_span = |location: &lintpile_core::Location, related: Option<usize>| {
                let Some(span) = invalid_text_span(ctx, location) else {
                    return;
                };
                let suffix =
                    related.map_or_else(String::new, |n| format!(" at related location {n}"));
                report.failures.push(RuleTestFailure {
                    mismatch: None,
                    fixture: ctx.rel_path.clone(),
                    line: location.line_col.map(|lc| lc.line),
                    message: format!(
                        "{} emitted an invalid UTF-8 byte range {}..{}{suffix}",
                        diag.rule_id, span.start, span.end
                    ),
                });
            };
            check_span(&diag.location, None);
            for (index, related) in diag.related.iter().enumerate() {
                check_span(&related.location, Some(index + 1));
            }
            observed.record(ctx, diag, capture);
        }
    }
    observed
}

fn verify_ruleid_assertions(
    rel_path: &Utf8Path,
    expected: &FixtureExpectations,
    actual_by_line: &Lines,
    registered: &Registry,
    report: &mut RuleTestReport,
) {
    for (line, expected_rules) in &expected.ruleid {
        for (rule_id, origin) in expected_rules {
            report.assertions_checked += 1;
            let matched = actual_by_line
                .get(line)
                .is_some_and(|set| set.contains_key(rule_id));
            if let Some(message) = expected.control_error(*line, "ruleid", rule_id, registered) {
                report.failures.push(RuleTestFailure {
                    mismatch: None,
                    fixture: rel_path.to_path_buf(),
                    line: Some(origin.line),
                    message,
                });
            } else if !matched {
                let found: Vec<String> = actual_by_line
                    .get(line)
                    .map_or_default(|s| s.keys().cloned().collect());
                report.failures.push(RuleTestFailure {
                    mismatch: Some(Mismatch::MissingHit {
                        rule_id: rule_id.clone(),
                        found: found.clone(),
                    }),
                    fixture: rel_path.to_path_buf(),
                    line: Some(*line),
                    message: format!(
                        "expected `ruleid: {rule_id}` on line {line}, but found {found:?}"
                    ),
                });
            }
        }
    }
}

fn verify_ok_assertions(
    rel_path: &Utf8Path,
    expected: &FixtureExpectations,
    actual_by_line: &Lines,
    registered: &Registry,
    report: &mut RuleTestReport,
) {
    for (line, forbidden_rules) in &expected.ok {
        for (rule_id, origin) in forbidden_rules {
            report.assertions_checked += 1;
            let triggered = actual_by_line
                .get(line)
                .is_some_and(|set| set.contains_key(rule_id));
            let (failure_line, message, mismatch) = if let Some(message) =
                expected.control_error(*line, "ok", rule_id, registered)
            {
                (origin.line, message, None)
            } else if triggered {
                (
                    *line,
                    format!("expected `ok: {rule_id}` on line {line}, but rule `{rule_id}` fired"),
                    Some(Mismatch::UnexpectedHit {
                        rule_id: rule_id.clone(),
                    }),
                )
            } else {
                continue;
            };
            report.failures.push(RuleTestFailure {
                mismatch,
                fixture: rel_path.to_path_buf(),
                line: Some(failure_line),
                message,
            });
        }
    }
}

fn verify_golden(
    ctx: &FileContext,
    fixed_golden: &Utf8Path,
    expect_change: bool,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    report: &mut RuleTestReport,
) -> Result<()> {
    let rel_path = &ctx.rel_path;
    if expect_change {
        report.fixed_files_checked += 1;
    } else {
        report.unchanged_files_checked += 1;
    }
    let expected_fixed = fs::read_to_string(fixed_golden)
        .with_context(|| format!("failed to read golden file `{fixed_golden}`"))?;
    if (ctx.bytes.as_slice() != expected_fixed.as_bytes()) != expect_change {
        let message = if expect_change {
            "Identical .fixed output cannot demonstrate a fix. Use .unchanged to assert preservation"
        } else {
            "An .unchanged companion must match the input exactly"
        };
        report.failures.push(RuleTestFailure {
            mismatch: None,
            fixture: rel_path.clone(),
            line: None,
            message: message.into(),
        });
        return Ok(());
    }
    // The convergence loop computes the current byte length on every pass.
    let meta = FileMetadata::default();
    let result = converge_file_fixes(
        &ctx.abs_path,
        rel_path,
        ctx.bytes.clone(),
        &meta,
        linters,
        config,
        false,
        DEFAULT_MAX_FIX_PASSES,
    );
    anyhow::ensure!(result.converged, "autofix failed to converge on {rel_path}");
    let expected = expected_fixed.as_bytes();
    let actual = result.final_bytes.as_slice();
    if actual != expected {
        let offset = expected
            .iter()
            .zip(actual)
            .take_while(|(a, b)| a == b)
            .count();
        let describe = |bytes: &[u8]| {
            let value = bytes.get(offset).map_or_else(
                || "EOF".to_owned(),
                |byte| format!("'{}'", byte.escape_ascii()),
            );
            format!("{value} ({} bytes)", bytes.len())
        };
        report.failures.push(RuleTestFailure {
            mismatch: None,
            fixture: rel_path.to_path_buf(),
            line: None,
            message: format!(
                "autofix output did not match `{fixed_golden}` at byte offset {offset}: expected {}, actual {}",
                describe(expected), describe(actual)
            ),
        });
    }
    Ok(())
}

// One assertion per example, polarity and ID. Keep the first directive on repeats.
#[derive(Clone, Copy)]
struct Directive {
    line: usize,
}

impl Directive {
    fn record(
        self,
        controls: &mut Controls,
        example: usize,
        ids: impl IntoIterator<Item = String>,
    ) {
        let by_id = controls.entry(example).or_default();
        for id in ids {
            by_id.entry(id).or_insert(self);
        }
    }
}

type Controls = BTreeMap<usize, BTreeMap<String, Directive>>;

// The v1 report exposes sorted ID lists, not internal directive positions.
fn serialize_controls<S: serde::Serializer>(
    controls: &Controls,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(
        controls
            .iter()
            .map(|(line, ids)| (line, ids.keys().collect::<Vec<_>>())),
    )
}

#[derive(Default, Serialize)]
struct FixtureExpectations {
    #[serde(skip)]
    targets: targets::Header,
    #[serde(skip)]
    exact: exact::Exact,
    #[serde(serialize_with = "serialize_controls")]
    ruleid: Controls,
    #[serde(serialize_with = "serialize_controls")]
    ok: Controls,
    dangling: BTreeSet<usize>,
}

impl FixtureExpectations {
    fn control_error(
        &self,
        line: usize,
        marker: &str,
        id: &str,
        registered: &Registry,
    ) -> Option<String> {
        let Some(rule) = registered.get(id) else {
            return Some(format!("unknown rule in `{marker}: {id}`"));
        };
        if rule.workspace_only {
            Some(format!("workspace-only rule in `{marker}: {id}`: use a workspace test or run `lintpile check` on the project"))
        } else if self.dangling.contains(&line) {
            Some(format!("missing target line after `{marker}: {id}`: put a nonblank example immediately below"))
        } else {
            None
        }
    }
}

fn parse_expectations(text: &str) -> FixtureExpectations {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = FixtureExpectations {
        targets: targets::Header::parse(&lines),
        ..Default::default()
    };
    let offsets: Vec<_> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();

    for (idx, line) in lines.iter().enumerate() {
        let mut target_line = idx + 2; // 1-based next line
                                       // Advance past stacked directive comments so multiple annotations can precede one line
        while target_line <= lines.len() {
            let candidate = lines[target_line - 1].trim();
            if out.targets.is_target(target_line - 1)
                || extract_rule_list(candidate, "ruleid:").is_some()
                || extract_rule_list(candidate, "ok:").is_some()
                || exact::directive(candidate).is_some()
            {
                target_line += 1;
            } else {
                break;
            }
        }

        let directive = Directive { line: idx + 1 };
        let line = directive_line(idx, line);
        if let Some(body) = exact::directive(line) {
            let target = lines
                .get(target_line - 1)
                .map(|l| (*l, offsets[target_line - 1]));
            if let Some(id) = out.exact.add(directive.line, body, target) {
                directive.record(&mut out.ruleid, target_line, [id]);
            }
            continue;
        }
        if let Some(rules) = extract_rule_list(line, "ruleid:") {
            directive.record(&mut out.ruleid, target_line, rules);
        }
        if let Some(rules) = extract_rule_list(line, "ok:") {
            directive.record(&mut out.ok, target_line, rules);
        }
    }

    for &line in out.ruleid.keys().chain(out.ok.keys()) {
        if lines.get(line - 1).is_none_or(|s| s.trim().is_empty()) {
            out.dangling.insert(line);
        }
    }
    out
}

#[test]
fn only_one_signature_at_byte_zero_can_precede_a_fixture_directive() {
    assert!(parse_expectations("x = '# ok: test/demo'\ntrace()\n")
        .ok
        .is_empty());
    for prefix in ["\u{feff}\u{feff}", " \u{feff}", "# note\n\u{feff}"] {
        let text = format!("{prefix}# ok: test/demo\ntrace()\n");
        assert!(parse_expectations(&text).ok.is_empty(), "{text:?}");
    }
}

fn extract_rule_list(line: &str, marker: &str) -> Option<Vec<String>> {
    // Only match directives inside comments (`//`, `#`, `--`, `/*`)
    let trimmed = line.trim();
    let is_comment = trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("--")
        || trimmed.starts_with("/*");
    if !is_comment {
        return None;
    }
    let pos = trimmed.find(marker)?;
    let rest = &trimmed[pos + marker.len()..];
    // Strip trailing `*/` if block comment
    let rest = rest.split("*/").next().unwrap_or(rest);
    let ids: Vec<String> = rest
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if ids.is_empty() {
        None
    } else {
        Some(ids)
    }
}

fn companion_path(fixture: &Utf8Path, kind: &str) -> Option<Utf8PathBuf> {
    let stem = fixture.file_stem()?;
    let ext = fixture.extension()?;
    let parent = fixture.parent()?;
    Some(parent.join(format!("{stem}.{kind}.{ext}")))
}

// The walker sorts paths and propagates traversal errors. Never infer missing
// inputs from a partial listing.
fn fixture_inventory(dir: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
    let mut files = Vec::new();
    collect_files_recursive(dir.as_std_path(), &|_| true, &mut files)?;
    files
        .into_iter()
        .map(|path| {
            Utf8PathBuf::from_path_buf(path)
                .map_err(|_| anyhow::anyhow!("Non-UTF-8 rule fixture path in {dir}"))
        })
        .collect()
}

fn companion_input(path: &Utf8Path) -> Option<Utf8PathBuf> {
    let (stem, marker) = path.file_stem()?.rsplit_once('.')?;
    if stem.is_empty() || !matches!(marker, "fixed" | "unchanged") {
        return None;
    }
    Some(path.with_file_name(format!("{stem}.{}", path.extension()?)))
}

#[test]
fn orphan_only_pack_reports_the_companion_but_unreadable_input_aborts() {
    let dir = tempfile::tempdir().unwrap();
    let root = Utf8Path::from_path(dir.path()).unwrap();
    let check = || run_inline_rule_tests(root, &[], &LintpileConfig::default());
    fs::write(root.join("case.unchanged.py"), "pass").unwrap();
    let report = check().unwrap();
    assert_eq!(report.files_tested, 0);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].fixture, "case.unchanged.py");
    fs::write(root.join("case.py"), [0xff]).unwrap();
    assert!(check().unwrap_err().to_string().contains("not valid UTF-8"));
    fs::write(root.join("case.py"), "pass").unwrap();
    assert!(check().unwrap().passed());
    fs::write(root.join("case.unchanged.fixed.py"), "pass").unwrap();
    assert_eq!(
        check().unwrap().failures[0].fixture,
        "case.unchanged.fixed.py"
    );
}

#[test]
fn fixture_spans_must_slice_their_own_text() {
    use lintpile_core::{Location, Span};
    let context = |bytes| FileContext::from_bytes("a.py".into(), "a.py".into(), bytes);
    let text = context("é".as_bytes().to_vec());
    let location = |path: &str, a, b| Location::file(path).with_span(Span::new(a, b), None);
    for (start, end) in [(0, 1), (1, 2), (0, 3)] {
        assert_eq!(
            invalid_text_span(&text, &location("a.py", start, end)),
            Some(Span::new(start, end))
        );
    }
    for loc in [
        location("a.py", 0, 2),
        location("a.py", 2, 2),
        location("b.py", 0, 1),
        Location::file("a.py"),
    ] {
        assert_eq!(invalid_text_span(&text, &loc), None);
    }
    assert_eq!(
        invalid_text_span(&context(vec![0xff]), &location("a.py", 0, 1)),
        None
    );
}

#[test]
fn exact_primary_does_not_hide_invalid_related_spans() {
    use lintpile_core::{Diagnostic, Location, RuleMetadata, Severity, Span};

    struct Sample(Diagnostic);
    impl Linter for Sample {
        fn name(&self) -> &'static str {
            "sample"
        }
        fn rules(&self) -> Vec<RuleMetadata> {
            Vec::new()
        }
        fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
            vec![self.0.clone()]
        }
    }

    let text = "é x";
    let ctx = FileContext::from_bytes("a.py".into(), "a.py".into(), text.as_bytes().to_vec());
    let at = |start, end| Location::file("a.py").with_span(Span::new(start, end), None);
    let run = |end| {
        let other = Location::file("b.py").with_span(Span::new(0, 1), None);
        let diag = Diagnostic::new("sample/x", "sample", Severity::Hint, "x", at(3, 4))
            .with_related(at(0, 2), "first")
            .with_related(at(0, end), "second")
            .with_related(other, "other file")
            .with_related(Location::file("a.py"), "file only")
            .with_related(at(4, 4), "EOF");
        let mut report = RuleTestReport::default();
        let mut exact = exact::Exact::default();
        exact.add(1, "sample/x 3..4", Some((text, 0)));
        let actual = observe(
            &ctx,
            &[Box::new(Sample(diag))],
            &LintpileConfig::default(),
            &mut report,
            &mut exact,
            &Capture::Summary,
        );
        assert_eq!(
            actual.lines,
            BTreeMap::from([(
                1,
                BTreeMap::from([("sample/x".into(), evidence::Hit::Match)])
            )])
        );
        exact.verify(&ctx.rel_path, &mut report);
        report.failures
    };
    assert!(run(2).is_empty());
    let failures = run(1);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].fixture, "a.py");
    assert_eq!(
        failures[0].message,
        "sample/x emitted an invalid UTF-8 byte range 0..1 at related location 2"
    );
}
