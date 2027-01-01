// lintpile-ignore-file[files/no-absolute-paths]: this file implements and unit-tests absolute path detection
use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_NO_ABSOLUTE_PATHS;
use lintpile_core::{Diagnostic, FileContext, Hint, RuleCategory, Severity, SourceSlice, Span};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_NO_ABSOLUTE_PATHS,
    name: "Forbid hardcoded absolute paths",
    description: "Detects machine-specific Windows/macOS/Linux user directory paths. Documentation, tests, fixtures and parser-recognized comments receive hints by default.",
    severity: Severity::Error,
    category: RuleCategory::Hygiene,
    fixable: false,
    tags: &["files", "portability", "cross-platform"],
    check: TextCheck { enabled: |cfg| cfg.forbid_absolute_paths, evaluate: Evaluate::Examples(check) },
};

use crate::absolute_paths::scan::find_machine_absolute_path;

// A test may still depend on a developer machine. Lower severity rather than
// skipping these findings, so projects can enforce the rule everywhere.
fn likely_path_example(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let file = parts.next().unwrap_or_default();
    if file.rsplit_once('.').is_some_and(|(stem, ext)| {
        ext.eq_ignore_ascii_case("md")
            || ext.eq_ignore_ascii_case("markdown")
            || stem.rsplit_once('.').is_some_and(|(_, suffix)| {
                suffix.eq_ignore_ascii_case("test") || suffix.eq_ignore_ascii_case("spec")
            })
    }) {
        return true;
    }
    parts.any(|part| {
        [
            "docs",
            "test",
            "tests",
            "fixtures",
            "__tests__",
            "__fixtures__",
        ]
        .iter()
        .any(|name| part.eq_ignore_ascii_case(name))
            || part
                .rsplit_once('.')
                .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("tests"))
    })
}

// Keep one finding per line, preferring the first live path over a leading example.
fn select_path<'a, 'src>(
    source: SourceSlice<'src>,
    examples: impl Fn() -> &'a [Span],
) -> Option<(SourceSlice<'src>, bool)> {
    let line = source.text();
    let mut first_example = None;
    let mut cursor = 0;
    while let Some((start, end)) = find_machine_absolute_path(&line[cursor..]) {
        let path = source.get(cursor + start..cursor + end)?;
        let ranges = examples();
        let pos = path.span().start;
        let next = ranges.partition_point(|range| range.end <= pos);
        let Some(example) = ranges.get(next).filter(|range| range.start <= pos) else {
            return Some((path, false));
        };
        first_example.get_or_insert((path, true));
        let end = (example.end - source.span().start).min(line.len());
        if end <= cursor || !line.is_char_boundary(end) {
            return Some((path, false));
        }
        cursor = end;
    }
    first_example
}

fn path_message(ctx: &FileContext, matched: &str, in_example: bool, example_file: bool) -> String {
    if in_example && ctx.rel_path.extension() == Some("json") {
        format!("machine-specific absolute path `{matched}` in a schema description")
    } else if in_example {
        format!("machine-specific absolute path `{matched}` in a comment or test scope")
    } else if example_file {
        format!("machine-specific absolute path `{matched}` in a test or documentation context")
    } else {
        format!("hardcoded machine-specific absolute path `{matched}`")
    }
}

// rule-source: files/no-absolute-paths paths
fn check<'a>(
    ctx: &FileContext,
    examples: &'a dyn Fn() -> &'a [Span],
    report: &Report,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(file) = ctx.source() else { return };
    let example_file = likely_path_example(ctx.rel_path.as_str());
    for source in file.lines() {
        let line = source.text();
        if let Some((local, in_example)) =
            select_path(source, || if example_file { &[] } else { examples() })
        {
            let example = example_file || in_example;
            let matched = local.text();
            let mut hit = report.at(
                local.span(),
                path_message(ctx, matched, in_example, example_file),
            );
            if example {
                hit.severity = Severity::Hint;
            }
            diags.push(hit
                .with_context_fingerprint(line)
                .with_hint(
                    Hint::new("If this path is used rather than illustrated, use a repository-relative path or environment variable.")
                        .with_steps([
                            "Use a path relative to the workspace/project root.",
                            "Or read the base directory from a config/environment variable.",
                        ]),
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ctx_from, FilesLinter};
    use lintpile_core::{Confidence, Linter, LintpileConfig};

    #[test]
    fn windows_prefixes_and_escaped_separators_preserve_source_bytes() {
        for path in [
            r"\\?\C:\Users\dev\My Game",
            r"C:\\Users\\dev\\My Game",
            r"\\\\?\\D:\\Users\\dev",
            r"c:/uSeRs\dev/game",
        ] {
            let line = format!("工具 = \"{path}\";");
            let (start, end) = find_machine_absolute_path(&line).unwrap();
            assert_eq!(&line[start..end], path);
        }
    }

    #[test]
    fn other_namespaces_do_not_turn_into_local_drive_paths() {
        for other in [
            r"C:Users\dev",
            r"\\server\share\Users\dev",
            r"\\?\UNC\server\share\Users\dev",
            r"\\.\PIPE\Users\dev",
            r"\\?\C:/Users/dev",
            r"\\?\C:\Users/dev",
            "file:///C:/Users/dev",
            "https://host/C:/Users/dev",
            "file:///home/user/game",
            "https://host/docs//home/player",
            "C:/Game/Content",
        ] {
            assert_eq!(find_machine_absolute_path(other), None, "{other}");
            let line = format!("'{other}', sdk='C:/Users/dev/live'");
            let (start, end) = find_machine_absolute_path(&line).unwrap();
            assert_eq!(&line[start..end], "C:/Users/dev/live");
        }
    }

    #[test]
    fn rejected_escape_sequence_does_not_consume_later_arguments() {
        let text = r#"{"command":"grep 'from \"\\./' /Users/dev/game"}"#;
        let (start, end) = find_machine_absolute_path(text).unwrap();
        assert_eq!(&text[start..end], "/Users/dev/game");
    }

    #[test]
    fn arguments_are_not_part_of_the_path() {
        let list = r#"paths="C:/Game;C:/Users/dev/sdk""#;
        let (start, end) = find_machine_absolute_path(list).unwrap();
        assert_eq!(&list[start..end], "C:/Users/dev/sdk");
        let text = r#"cmd="C:/Program Files/Game/app.exe --player=test""#;
        let (start, end) = find_machine_absolute_path(text).unwrap();
        assert_eq!(&text[start..end], "C:/Program Files/Game/app.exe");
    }

    #[test]
    fn quoted_path_boundaries_are_independent_of_the_root() {
        for path in [
            "C:/Program Files/My Game/Editor.exe",
            r"D:\Program Files (x86)\My SDK (Beta)\tool.exe",
            "C:/Users/First Last/My Game",
            "/home/player/My Game (Debug)/save",
        ] {
            for quote in ['\'', '"', '`'] {
                let line = format!("sdk={quote}{path}{quote}; next");
                let (start, end) = find_machine_absolute_path(&line).unwrap();
                assert_eq!(&line[start..end], path);
            }
        }
        assert_eq!(
            find_machine_absolute_path(r#""C:/Program Files Backup/sdk""#),
            None
        );
        for line in [
            "C:/Program Files (x86)/Tool next",
            "\"C:/Program Files (x86)/Tool next",
        ] {
            let (start, end) = find_machine_absolute_path(line).unwrap();
            assert_eq!(&line[start..end], "C:/Program Files (x86)/Tool");
        }
    }

    #[test]
    fn parse_only_when_a_match_could_change_severity() {
        for (name, text) in [
            ("main.ts", "let x = 1;"),
            ("tests/main.ts", "// /home/player/game"),
        ] {
            let ctx = ctx_from(name, text.as_bytes());
            FilesLinter::check_with_path_examples(&ctx, &LintpileConfig::default(), || {
                panic!("unexpected parse of {name}")
            });
        }
        let ctx = ctx_from("demo.ts", b"// /home/player/game\n");
        let hits = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        assert!(hits
            .iter()
            .any(|hit| hit.rule_id == RULE_NO_ABSOLUTE_PATHS && hit.severity == Severity::Error));
    }

    #[test]
    fn program_files_spans_include_the_root_and_suffix() {
        for path in [
            "C:/Program Files/Engine",
            r"D:\Program Files (x86)\SDK\bin",
            "e:/PROGRAM FILES (X86)/工具",
            r"C:\Program Files",
            "C:/Program Files (x86)",
        ] {
            let text = format!("[工具]\r\nsdk=\"{path}\"; next\r\n");
            let ctx = ctx_from("config.ini", text.as_bytes());
            let hits: Vec<_> = FilesLinter::new()
                .check_file(&ctx, &LintpileConfig::default())
                .into_iter()
                .filter(|hit| hit.rule_id == RULE_NO_ABSOLUTE_PATHS)
                .collect();
            assert_eq!(hits.len(), 1);
            let hit = &hits[0];
            let span = hit.location.span.unwrap();
            assert_eq!(&text[span.start..span.end], path);
            assert_eq!(
                hit.message,
                format!("hardcoded machine-specific absolute path `{path}`")
            );
            assert!(hit.fix.is_none());
        }
    }

    #[test]
    fn program_files_lookalikes_do_not_mask_later_paths() {
        for path in [
            "C:/Program FilesBackup",
            r"D:\Program Files-old\sdk",
            "C:/Program Files工具",
        ] {
            assert_eq!(find_machine_absolute_path(path), None);
            let line = format!("{path}, C:/Users/player/game");
            let (start, end) = find_machine_absolute_path(&line).unwrap();
            assert_eq!(&line[start..end], "C:/Users/player/game");
        }
    }

    #[test]
    fn home_prefixes_are_not_user_paths() {
        for root in ["/Users/", "/home/", "C:/Users/", r"D:\Users\"] {
            let line = format!("starts_with('{root}')");
            assert_eq!(find_machine_absolute_path(&line), None, "{root}");
            let line = format!("'{root}', '{root}alice/game'");
            let (start, end) = find_machine_absolute_path(&line).unwrap();
            assert_eq!(&line[start..end], format!("{root}alice/game"));
        }
    }

    #[test]
    fn absolute_paths_remain_visible_in_examples() {
        for (path, advisory) in [
            ("README.MD", true),
            ("usage.markdown", true),
            ("docs/paths.json", true),
            ("game/Game.Tests/Map.cs", true),
            ("src/Contests/Map.cs", false),
            ("tests/input.txt", true),
            (r"game\Test\map.cs", true),
            ("tools/fixtures/capture.jsonl", true),
            ("src/load.test.ts", true),
            ("src/load.spec.tsx", true),
            ("src/contest/map.cs", false),
            ("src/fixtures-old/sdk.toml", false),
            ("src/load.test.ts.bak", false),
            ("src/config.json", false),
        ] {
            let ctx = ctx_from(path, b"root=/home/alice/game\n");
            let hits = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
            assert_eq!(hits.len(), 1, "{path}");
            let hit = &hits[0];
            assert_eq!(hit.rule_id, RULE_NO_ABSOLUTE_PATHS);
            let expected = if advisory {
                (Severity::Hint, Confidence::High)
            } else {
                (Severity::Error, Confidence::High)
            };
            assert_eq!((hit.severity, hit.confidence), expected, "{path}");
        }
    }

    #[test]
    fn detects_hardcoded_absolute_paths() {
        let ctx = ctx_from("config.toml", b"sdk = \"C:\\Users\\alice\\sdk\"\n");
        let diags = FilesLinter::new().check_file(&ctx, &LintpileConfig::default());
        assert!(diags.iter().any(|d| d.rule_id == RULE_NO_ABSOLUTE_PATHS));
    }
}
