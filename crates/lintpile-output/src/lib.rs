use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Diagnostic, FixSafety, LineCol, LineIndex, OutputFormat, RuleMetadata, Severity, TextEdit,
};
use lintpile_telemetry::{RunMetrics, SourceCoverage};
use owo_colors::OwoColorize;
use serde::Serialize;
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

type SourceCache = BTreeMap<Utf8PathBuf, Option<(String, LineIndex)>>;

// Mark affected files unavailable before rendering. Another diagnostic could
// otherwise quote the same sensitive line first.
fn source_cache(rules: &[RuleMetadata], diagnostics: &[Diagnostic]) -> SourceCache {
    let private: BTreeSet<_> = rules
        .iter()
        .filter(|rule| rule.tags.iter().any(|tag| tag == "no-snippet"))
        .map(|rule| rule.id.as_str())
        .collect();
    if private.is_empty() {
        return SourceCache::new();
    }
    diagnostics
        .iter()
        .filter(|diag| private.contains(diag.rule_id.as_str()))
        .map(|diag| (diag.location.path.clone(), None))
        .collect()
}

#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    tool: &'static str,
    version: &'static str,
    diagnostics: &'a [Diagnostic],
    metrics: &'a RunMetrics,
    #[serde(skip_serializing_if = "lintpile_core::InputGaps::is_empty")]
    input_gaps: &'a lintpile_core::InputGaps,
}

/// Renders diagnostics and metrics to `writer` in the requested `OutputFormat`.
pub fn render_report<W: Write>(
    writer: &mut W,
    format: OutputFormat,
    root: &Utf8Path,
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
    show_stats: bool,
) -> Result<()> {
    match format {
        OutputFormat::Human => render_human(writer, root, rules, diagnostics, metrics, show_stats),
        OutputFormat::Agent => render_agent(writer, root, rules, diagnostics, metrics),
        OutputFormat::Json => render_json(writer, diagnostics, metrics),
        OutputFormat::Sarif => render_sarif(writer, rules, diagnostics, metrics),
        OutputFormat::Github => {
            if metrics.source_coverage.incomplete() {
                writeln!(
                    writer,
                    "::warning title=Incomplete source coverage::{}",
                    coverage_message(metrics.source_coverage)
                )?;
            }
            render_github(writer, diagnostics)
        }
    }
}

fn lookup_line_text<'a>(
    cache: &'a mut SourceCache,
    root: &Utf8Path,
    rel_path: &Utf8Path,
    line: usize,
) -> Option<&'a str> {
    let key = rel_path.to_owned();
    let entry = cache.entry(key).or_insert_with(|| {
        let abs = root.join(rel_path);
        let text = fs::read_to_string(&abs).ok()?;
        let idx = LineIndex::new(&text);
        Some((text, idx))
    });
    entry
        .as_ref()
        .and_then(|(text, idx)| idx.line_text(text, line))
}

fn render_human<W: Write>(
    w: &mut W,
    root: &Utf8Path,
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
    show_stats: bool,
) -> Result<()> {
    let mut file_cache = source_cache(rules, diagnostics);
    for diag in diagnostics {
        render_human_diagnostic(w, root, diag, &mut file_cache)?;
    }
    render_human_summary(w, diagnostics, metrics)?;
    if show_stats {
        render_human_stats(w, metrics)?;
    }
    Ok(())
}

fn render_human_diagnostic<W: Write>(
    w: &mut W,
    root: &Utf8Path,
    diag: &Diagnostic,
    file_cache: &mut SourceCache,
) -> Result<()> {
    let sev_badge = match diag.severity {
        Severity::Error => "error".red().bold().to_string(),
        Severity::Warning => "warning".yellow().bold().to_string(),
        Severity::Info => "info".cyan().bold().to_string(),
        Severity::Hint => "hint".blue().bold().to_string(),
    };
    let loc_str = diag.location.line_col.map_or_else(
        || diag.location.path.to_string(),
        |lc| format!("{}:{}:{}", diag.location.path, lc.line, lc.column),
    );
    writeln!(w, "{sev_badge}[{}]: {}", diag.rule_id.bold(), diag.message)?;
    writeln!(w, "  {} {}", "-->".blue().bold(), loc_str)?;

    if let Some(lc) = diag.location.line_col {
        render_source_snippet(w, root, diag, lc, file_cache)?;
    }
    for rel in &diag.related {
        writeln!(
            w,
            "  {} {}: {}",
            "note:".cyan().bold(),
            rel.location.path,
            rel.message
        )?;
    }
    if let Some(fix) = diag.offered_fix() {
        let safety = match fix.safety {
            FixSafety::Safe => "safe autofix".green().to_string(),
            FixSafety::Unsafe => "unsafe autofix (--unsafe-fixes)".yellow().to_string(),
        };
        writeln!(
            w,
            "  {} {} [{}]",
            "fix:".green().bold(),
            fix.message,
            safety
        )?;
    }
    if let Some(hint) = &diag.hint {
        writeln!(w, "  {} {}", "hint:".cyan().bold(), hint.message)?;
        for step in &hint.steps {
            writeln!(w, "        - {step}")?;
        }
        if let Some(url) = &hint.docs_url {
            writeln!(w, "        docs: {url}")?;
        }
    }
    writeln!(w)?;
    Ok(())
}

// Keep the source and the marker independent of terminal tab stops.
fn expand_tabs(text: &str) -> Cow<'_, str> {
    if text.contains('\t') {
        Cow::Owned(text.replace('\t', "    "))
    } else {
        Cow::Borrowed(text)
    }
}

fn render_source_snippet<W: Write>(
    w: &mut W,
    root: &Utf8Path,
    diag: &Diagnostic,
    lc: LineCol,
    file_cache: &mut SourceCache,
) -> Result<()> {
    let Some(line_str) = lookup_line_text(file_cache, root, &diag.location.path, lc.line) else {
        return Ok(());
    };
    // Columns count scalar values, spans count bytes, but the marker occupies cells.
    let start = line_str
        .char_indices()
        .nth(lc.column.saturating_sub(1))
        .map_or(line_str.len(), |(offset, _)| offset);
    let (prefix, rest) = line_str.split_at(start);
    let caret_pad = " ".repeat(expand_tabs(prefix).width());
    let caret_len = diag.location.span.map_or(1, |span| {
        let bytes = span.end.saturating_sub(span.start).min(rest.len());
        rest.get(..bytes)
            .map_or(1, |text| expand_tabs(text).width().clamp(1, 40))
    });
    let line_str = expand_tabs(line_str);
    let gutter = format!("{:>4}", lc.line);
    writeln!(w, "     {}", "|".blue().bold())?;
    writeln!(
        w,
        "{} {} {}",
        gutter.blue().bold(),
        "|".blue().bold(),
        line_str
    )?;
    writeln!(
        w,
        "     {} {}{}",
        "|".blue().bold(),
        caret_pad,
        "^".repeat(caret_len).yellow().bold()
    )?;
    Ok(())
}

/// Describe unavailable source inputs without deciding whether they block a run.
pub fn coverage_message(coverage: SourceCoverage) -> String {
    let mut reasons = Vec::new();
    if coverage.over_limit != 0 {
        reasons.push(format!(
            "{} source file(s) exceeded workspace.max_text_read_bytes ({} bytes). Review the limit and rerun.",
            coverage.over_limit, coverage.max_text_read_bytes
        ));
    }
    if coverage.binary != 0 {
        reasons.push(format!(
            "{} source file(s) classified as binary.",
            coverage.binary
        ));
    }
    if coverage.invalid_utf8 != 0 {
        reasons.push(format!(
            "{} source file(s) contain invalid UTF-8.",
            coverage.invalid_utf8
        ));
    }
    if coverage.symlink != 0 {
        reasons.push(format!(
            "{} required graph source(s) are symlinks. Provide regular files; links are not followed.",
            coverage.symlink
        ));
    }
    if let Some(count) = coverage.unresolved_targets {
        reasons.push(format!("{count} required target version(s) unresolved. Run lintpile context and correct invalid fields or set explicit targets."));
    }
    if coverage.partial_inventories != 0 {
        reasons.push(format!(
            "{} workspace inventory check(s) incomplete. Check for missing inputs, parse failures or ambiguous declarations.",
            coverage.partial_inventories
        ));
    }
    reasons.join(" ")
}

fn render_human_summary<W: Write>(
    w: &mut W,
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
) -> Result<()> {
    if metrics.source_coverage.incomplete() {
        writeln!(
            w,
            "Incomplete source coverage. {}",
            coverage_message(metrics.source_coverage)
        )?;
        if diagnostics.is_empty() {
            return Ok(());
        }
    }
    if diagnostics.is_empty() {
        writeln!(
            w,
            "{} Scanned {} file(s) in {}ms — no issues found.",
            "OK".green().bold(),
            metrics.files_scanned,
            metrics.total_duration_ms
        )?;
        return Ok(());
    }
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let fixable = diagnostics
        .iter()
        .filter(|d| d.offered_fix().is_some())
        .count();
    writeln!(
        w,
        "Found {} diagnostic(s) ({errors} error(s), {warnings} warning(s), {fixable} fixable) across {} file(s) in {}ms.",
        diagnostics.len(),
        metrics.files_scanned,
        metrics.total_duration_ms
    )?;
    Ok(())
}

fn render_human_stats<W: Write>(w: &mut W, metrics: &RunMetrics) -> Result<()> {
    writeln!(w, "\nTelemetry:")?;
    writeln!(w, "  files scanned:        {}", metrics.files_scanned)?;
    writeln!(
        w,
        "  binary files skipped: {}",
        metrics.files_skipped_binary
    )?;
    writeln!(w, "  large files metadata: {}", metrics.files_skipped_large)?;
    writeln!(
        w,
        "  incremental cache:    {} hit(s), {} miss(es)",
        metrics.cache_hits, metrics.cache_misses
    )?;
    writeln!(w, "  bytes read:           {}", metrics.bytes_read)?;
    writeln!(
        w,
        "  suppressed:           {}",
        metrics.diagnostics_suppressed
    )?;
    writeln!(
        w,
        "  baselined:            {}",
        metrics.diagnostics_baselined
    )?;
    writeln!(w, "  fixes applied:        {}", metrics.fixes_applied)?;
    writeln!(w, "  fix passes total:     {}", metrics.fix_passes_total)?;
    for (linter, ms) in &metrics.linter_durations_ms {
        writeln!(w, "  linter[{linter}]:       {ms}ms")?;
    }
    if !metrics.slowest_files.is_empty() {
        writeln!(w, "  slowest files:")?;
        for f in &metrics.slowest_files {
            writeln!(w, "    {:>4}ms  {}", f.duration_ms, f.path)?;
        }
    }
    Ok(())
}

fn render_agent<W: Write>(
    w: &mut W,
    root: &Utf8Path,
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
) -> Result<()> {
    let mut file_cache = source_cache(rules, diagnostics);
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let fixable_safe = diagnostics
        .iter()
        .filter(|d| d.offered_fix().is_some_and(|f| f.safety == FixSafety::Safe))
        .count();
    let fixable_unsafe = diagnostics
        .iter()
        .filter(|d| {
            d.offered_fix()
                .is_some_and(|f| f.safety == FixSafety::Unsafe)
        })
        .count();

    let recommended_next_command = if diagnostics.is_empty() {
        None
    } else {
        Some("lintpile explain <rule_id>")
    };

    let findings: Vec<Value> = diagnostics
        .iter()
        .map(|d| {
            let snippet = d.location.line_col.and_then(|lc| {
                lookup_line_text(&mut file_cache, root, &d.location.path, lc.line)
                    .map(ToOwned::to_owned)
            });

            json!({
                "rule_id": d.rule_id,
                "linter": d.linter,
                "severity": d.severity.as_str(),
                "category": d.category.as_str(),
                "confidence": d.confidence.as_str(),
                "file": d.location.path.as_str().replace('\\', "/"),
                "line": d.location.line_col.map(|lc| lc.line),
                "col": d.location.line_col.map(|lc| lc.column),
                "span": d.location.span,
                "snippet": snippet,
                "message": d.message,
                "fix": d.offered_fix().map(|f| json!({
                    "safety": f.safety,
                    "message": f.message,
                    "edit_count": f.edits.len(),
                })),
                "hint": d.hint,
                "related": d.related.iter().map(|r| json!({
                    "file": r.location.path.as_str().replace('\\', "/"),
                    "message": r.message,
                })).collect::<Vec<_>>(),
                "fingerprint": d.fingerprint,
            })
        })
        .collect();

    let mut payload = json!({
        "schema_version": "lintpile.agent.v2",
        "summary": {
            "status": if metrics.source_coverage.incomplete() { "incomplete" } else if diagnostics.is_empty() { "clean" } else { "violations" },
            "source_coverage": metrics.source_coverage,
            "enforcement": metrics.enforcement,
            "files_scanned": metrics.files_scanned,
            "duration_ms": metrics.total_duration_ms,
            "errors": errors,
            "warnings": warnings,
            "fixable_safe": fixable_safe,
            "fixable_unsafe": fixable_unsafe,
            "recommended_next_command": recommended_next_command,
        },
        "findings": findings,
    });
    if !metrics.input_gaps.is_empty() {
        payload["summary"]["input_gaps"] = json!(metrics.input_gaps);
    }
    writeln!(w, "{}", serde_json::to_string_pretty(&payload)?)?;
    Ok(())
}

fn render_json<W: Write>(
    w: &mut W,
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
) -> Result<()> {
    let report = JsonReport {
        tool: "lintpile",
        version: env!("CARGO_PKG_VERSION"),
        diagnostics,
        metrics,
        input_gaps: &metrics.input_gaps,
    };
    writeln!(w, "{}", serde_json::to_string_pretty(&report)?)?;
    Ok(())
}

/// Builds an OASIS SARIF 2.1.0 log validated against `serde_sarif::sarif::Sarif`.
/// Pass engine diagnostics for source-checked offers. This renderer honors
/// withheld actions and safety labels but cannot validate raw rules against source.
pub fn build_sarif(
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
) -> Result<serde_sarif::sarif::Sarif> {
    build_run_sarif(rules, diagnostics, None)
}

fn build_run_sarif(
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
    metrics: Option<&RunMetrics>,
) -> Result<serde_sarif::sarif::Sarif> {
    let sarif_rules: Vec<Value> = rules
        .iter()
        .map(|r| {
            let mut obj = json!({
                "id": r.id,
                "name": r.name,
                "shortDescription": { "text": r.name },
                "fullDescription": { "text": r.description },
                "defaultConfiguration": {
                    "level": sarif_level(r.default_severity),
                },
                "properties": {
                    "linter": r.linter,
                    "fixable": r.fixable,
                    "tags": r.tags,
                }
            });
            if let Some(url) = &r.docs_url {
                obj["helpUri"] = json!(url);
            }
            obj
        })
        .collect();

    let sarif_results: Vec<Value> = diagnostics.iter().map(diagnostic_to_sarif_result).collect();

    let mut raw = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "lintpile",
                    "version": env!("CARGO_PKG_VERSION"),
                    "rules": sarif_rules,
                }
            },
            "results": sarif_results,
        }]
    });

    if let Some(metrics) = metrics {
        raw["runs"][0]["properties"] = json!({
            "source_coverage": metrics.source_coverage,
            "enforcement": metrics.enforcement,
        });
        if !metrics.input_gaps.is_empty() {
            raw["runs"][0]["properties"]["input_gaps"] = json!(metrics.input_gaps);
        }
    }
    let sarif: serde_sarif::sarif::Sarif = serde_json::from_value(raw)?;
    Ok(sarif)
}

fn diagnostic_to_sarif_result(d: &Diagnostic) -> Value {
    let uri = d.location.path.as_str().replace('\\', "/");
    let mut physical = json!({
        "artifactLocation": { "uri": uri }
    });
    if let Some(lc) = d.location.line_col {
        let mut region = json!({
            "startLine": lc.line,
            "startColumn": lc.column,
        });
        if let Some(span) = d.location.span {
            region["byteOffset"] = json!(span.start);
            region["byteLength"] = json!(span.end.saturating_sub(span.start));
        }
        physical["region"] = region;
    }

    let mut result = json!({
        "ruleId": d.rule_id,
        "level": sarif_level(d.severity),
        "message": { "text": d.message },
        "locations": [{ "physicalLocation": physical }],
        "partialFingerprints": {
            "lintpile/v1": d.fingerprint,
        },
    });

    if !d.related.is_empty() {
        let related: Vec<Value> = d
            .related
            .iter()
            .enumerate()
            .map(|(i, rel)| {
                json!({
                    "id": i + 1,
                    "message": { "text": rel.message },
                    "physicalLocation": {
                        "artifactLocation": {
                            "uri": rel.location.path.as_str().replace('\\', "/")
                        }
                    }
                })
            })
            .collect();
        result["relatedLocations"] = json!(related);
    }

    // SARIF consumers may offer every replacement without reading custom properties.
    if let Some(fix) = d
        .offered_fix()
        .filter(|fix| fix.safety == FixSafety::Safe && !TextEdit::group_overlaps(&fix.edits))
    {
        let replacements: Vec<Value> = fix
            .edits
            .iter()
            .map(|e| {
                json!({
                    "deletedRegion": {
                        "byteOffset": e.span.start,
                        "byteLength": e.span.end.saturating_sub(e.span.start),
                    },
                    "insertedContent": {
                        "text": e.replacement,
                    }
                })
            })
            .collect();
        result["fixes"] = json!([{
            "description": { "text": fix.message },
            "artifactChanges": [{
                "artifactLocation": { "uri": uri },
                "replacements": replacements,
            }]
        }]);
    }

    if let Some(hint) = &d.hint {
        result["properties"] = json!({
            "linter": d.linter,
            "category": d.category.as_str(),
            "confidence": d.confidence.as_str(),
            "hint": hint,
        });
    }

    result
}

fn render_sarif<W: Write>(
    w: &mut W,
    rules: &[RuleMetadata],
    diagnostics: &[Diagnostic],
    metrics: &RunMetrics,
) -> Result<()> {
    let sarif = build_run_sarif(rules, diagnostics, Some(metrics))?;
    writeln!(w, "{}", serde_json::to_string_pretty(&sarif)?)?;
    Ok(())
}

// GitHub Actions decodes percent last. Protect literal escapes before
// introducing our own, and reserve property delimiters only in the header.
fn github_data(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn github_property(value: &str) -> String {
    github_data(value).replace(':', "%3A").replace(',', "%2C")
}

fn render_github<W: Write>(w: &mut W, diagnostics: &[Diagnostic]) -> Result<()> {
    for d in diagnostics {
        let cmd = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info | Severity::Hint => "notice",
        };
        let file = github_property(&d.location.path.as_str().replace('\\', "/"));
        let (line, col) = d
            .location
            .line_col
            .map_or((1, 1), |lc| (lc.line, lc.column));
        let msg = github_data(&d.message);
        writeln!(
            w,
            "::{cmd} file={file},line={line},col={col},title={}::{msg}",
            github_property(&d.rule_id)
        )?;
    }
    Ok(())
}

fn sarif_level(sev: Severity) -> &'static str {
    match sev {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info | Severity::Hint => "note",
    }
}

#[cfg(test)]
mod tests {
    use lintpile_core::{Hint, Location, Span};

    use super::*;

    #[test]
    fn snippet_keys_use_host_path_components_not_display_strings() {
        let cache = SourceCache::from([("game/tool.py".into(), None)]);
        assert!(cache.contains_key(Utf8Path::new("game/./tool.py")));
        assert_eq!(
            cache.contains_key(Utf8Path::new(r"game\tool.py")),
            cfg!(windows)
        );
    }

    #[test]
    fn human_snippets_use_display_cells() {
        let long = "0123456789".repeat(5);
        for (line, column, bytes, shown, padding, width) in [
            ("abc", 2, 2, "abc", 1, 2),
            ("界x", 2, 1, "界x", 2, 1),
            ("é", 1, 2, "é", 0, 1),
            ("e\u{301}界", 3, 3, "e\u{301}界", 1, 2),
            ("\tx\t", 2, 2, "    x    ", 4, 5),
            ("abc", 2, 9, "abc", 1, 2),
            ("ab", 3, 0, "ab", 2, 1),
            ("界", 1, 1, "界", 0, 1),
            ("ab", usize::MAX, 1, "ab", 2, 1),
            (long.as_str(), 1, 50, long.as_str(), 0, 40),
        ] {
            let path = "demo.txt";
            let mut cache =
                SourceCache::from([(path.into(), Some((line.to_owned(), LineIndex::new(line))))]);
            let lc = LineCol { line: 1, column };
            let start = line
                .char_indices()
                .nth(column - 1)
                .map_or(line.len(), |(i, _)| i);
            let diag = Diagnostic::new(
                "test",
                "test",
                Severity::Warning,
                "demo",
                Location::file(path).with_span(Span::new(start, start + bytes), Some(lc)),
            );
            let mut output = Vec::new();
            render_source_snippet(&mut output, Utf8Path::new("."), &diag, lc, &mut cache).unwrap();
            let bar = "|".blue().bold().to_string();
            let number = "   1".blue().bold().to_string();
            let mark = "^".repeat(width).yellow().bold().to_string();
            assert_eq!(
                String::from_utf8(output).unwrap(),
                format!(
                    "     {bar}\n{number} {bar} {shown}\n     {bar} {}{mark}\n",
                    " ".repeat(padding)
                )
            );
        }
    }

    #[test]
    fn sarif_withholds_the_whole_conflicting_group_but_keeps_independent_fixes() {
        use lintpile_core::Fix;

        let diagnostic = |ranges: &[(usize, usize)]| {
            Diagnostic::new(
                "test/edit",
                "test",
                Severity::Warning,
                "rewrite",
                Location::file("a.py"),
            )
            .with_fix(Fix {
                message: "replace".into(),
                safety: FixSafety::Safe,
                edits: ranges
                    .iter()
                    .map(|&(start, end)| TextEdit {
                        span: Span::new(start, end),
                        replacement: "x".into(),
                    })
                    .collect(),
            })
        };
        let diagnostics = [
            diagnostic(&[(1, 5), (1, 5)]),
            diagnostic(&[(3, 6), (8, 9), (1, 4)]),
            diagnostic(&[(1, 1), (1, 4)]),
            diagnostic(&[(1, 5), (2, 2)]),
            diagnostic(&[(4, 6), (1, 4), (6, 6)]),
            diagnostic(&[(1, 5)]),
        ];
        let log = serde_json::to_value(build_sarif(&[], &diagnostics).unwrap()).unwrap();
        let results = log["runs"][0]["results"].as_array().unwrap();
        assert_eq!(results.len(), diagnostics.len());
        for result in &results[..4] {
            assert_eq!(result["ruleId"], "test/edit");
            assert!(result.get("fixes").is_none(), "{result}");
        }
        for (result, expected) in results[4..].iter().zip([vec![4, 1, 6], vec![1]]) {
            let edits = &result["fixes"][0]["artifactChanges"][0]["replacements"];
            let offsets: Vec<_> = edits
                .as_array()
                .unwrap()
                .iter()
                .map(|edit| &edit["deletedRegion"]["byteOffset"])
                .collect();
            assert_eq!(json!(offsets), json!(expected));
        }
    }

    #[test]
    fn sarif_output_validates_against_schema_types() {
        let rule = RuleMetadata {
            id: "files/no-bom".into(),
            linter: "files".into(),
            name: "No BOM".into(),
            description: "Disallow BOM".into(),
            default_severity: Severity::Warning,
            category: lintpile_core::RuleCategory::Hygiene,
            confidence: lintpile_core::Confidence::High,
            fixable: true,
            tags: vec!["files".into()],
            requires: std::collections::BTreeMap::new(),
            maturity: lintpile_core::RuleMaturity::Unassessed,
            docs_url: None,
        };
        let diag = Diagnostic::new(
            "files/no-bom",
            "files",
            Severity::Warning,
            "BOM detected",
            Location::file(Utf8PathBuf::from("src/lib.rs")).with_span(
                Span::new(0, 3),
                Some(lintpile_core::LineCol { line: 1, column: 1 }),
            ),
        )
        .with_hint(Hint::new("Remove BOM"));

        let sarif = build_sarif(&[rule], &[diag]).expect("valid sarif");
        assert_eq!(sarif.runs.len(), 1);
    }

    #[test]
    fn github_escapes_properties_and_message_as_one_command() {
        let diag = Diagnostic::new(
            "game/ui:label,100%\r\n",
            "game",
            Severity::Error,
            "Progress: 50%, literal %0A\r\nnext: %2C",
            Location::file(Utf8PathBuf::from("Art\\雪,slot=1%2C::old.ts")),
        );
        let mut buf = Vec::new();
        render_github(&mut buf, &[diag]).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            concat!(
                "::error file=Art/雪%2Cslot=1%252C%3A%3Aold.ts,line=1,col=1,",
                "title=game/ui%3Alabel%2C100%25%0D%0A::",
                "Progress: 50%25, literal %250A%0D%0Anext: %252C\n"
            )
        );
    }

    #[test]
    fn snapshot_github_annotations_output() {
        let diag = Diagnostic::new(
            "files/no-bom",
            "files",
            Severity::Warning,
            "file starts with a UTF-8 Byte Order Mark (BOM)",
            Location::file(Utf8PathBuf::from("src\\main.rs")).with_span(
                Span::new(0, 3),
                Some(lintpile_core::LineCol { line: 1, column: 1 }),
            ),
        );
        let mut buf = Vec::new();
        render_report(
            &mut buf,
            OutputFormat::Github,
            Utf8Path::new("."),
            &[],
            &[diag],
            &RunMetrics::default(),
            false,
        )
        .unwrap();
        let rendered = String::from_utf8(buf).unwrap();
        insta::assert_snapshot!(
            rendered,
            @"::warning file=src/main.rs,line=1,col=1,title=files/no-bom::file starts with a UTF-8 Byte Order Mark (BOM)\n"
        );
    }
}
