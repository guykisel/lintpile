//! UHT compares the include spelling with this header's generated filename.
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, Severity, Span,
};
use tree_sitter::Node;

use crate::{LINTER_NAME, RULE_CPP_GENERATED_INCLUDE_ORDER};

// rule-source: unreal/cpp-generated-include-order tree
pub(super) fn check(ctx: &FileContext, text: &str, root: Node<'_>, out: &mut Vec<Diagnostic>) {
    let Some(stem) = ctx.rel_path.file_stem() else {
        return;
    };
    // Recovery could put a conditional directive at translation-unit scope.
    if root.has_error() {
        return;
    }
    let expected = format!("{stem}.generated.h");
    let mut seen = false;
    // Only direct children: do not predict which conditional branches UHT sees.
    for include in root.named_children(&mut root.walk()) {
        if include.kind() != "preproc_include" {
            continue;
        }
        let Some(path) = include.child_by_field_name("path") else {
            continue;
        };
        let raw = &text[path.byte_range()];
        let name = match path.kind() {
            "string_literal" => raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')),
            "system_lib_string" => raw.strip_prefix('<').and_then(|s| s.strip_suffix('>')),
            _ => None,
        };
        let Some(name) = name else { continue };
        if !seen {
            seen = name.eq_ignore_ascii_case(&expected);
            continue;
        }
        let span = Span::new(include.start_byte(), path.end_byte());
        out.push(
            Diagnostic::new(
                RULE_CPP_GENERATED_INCLUDE_ORDER,
                LINTER_NAME,
                Severity::Error,
                format!("UnrealHeaderTool requires `{expected}` to be the last include"),
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start)),
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High)
            .with_hint(Hint::new(
                "Move this include above the generated header or remove it if redundant.",
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::{cpp::check_cpp_file, UnrealLinter};
    use lintpile_core::Linter;
    use lintpile_core::{Confidence, Diagnostic, FileContext, LintpileConfig, Severity};

    const OWN: &str = "#include \"Tile.generated.h\"\n";
    const LATE: &str = "#include <vector>\n";
    const CLASS: &str = "UCLASS()\nclass GAME_API UTile : public UObject { GENERATED_BODY() };\n";

    fn hits(path: &str, source: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(path.into(), path.into(), source.as_bytes().to_vec());
        check_cpp_file(&ctx, &LintpileConfig::default())
            .into_iter()
            .filter(|d| d.rule_id == "unreal/cpp-generated-include-order")
            .collect()
    }

    #[test]
    fn generated_include_reports_each_late_directive() {
        let source = format!("// 🎨\r\n# include <TILE.generated.h>\r\n# include \"Extra.h\" // note\r\n{OWN}{CLASS}");
        let ds = hits("Public/Tile.h", &source);
        assert_eq!(ds.len(), 2);
        let metadata = UnrealLinter
            .rules()
            .into_iter()
            .find(|r| r.id == ds[0].rule_id)
            .unwrap();
        assert!(!metadata.fixable);
        assert_eq!(metadata.default_severity, ds[0].severity);
        for (d, expected) in ds.iter().zip(["# include \"Extra.h\"", OWN.trim()]) {
            let span = d.location.span.unwrap();
            assert_eq!(&source[span.start..span.end], expected);
            assert_eq!(d.severity, Severity::Error);
            assert_eq!(d.confidence, Confidence::High);
            assert!(d.fix.is_none());
        }
        assert_eq!(ds[0].location.line_col.unwrap().line, 3);
        let structure = "USTRUCT()\nstruct FTile { GENERATED_BODY() };\n";
        assert_eq!(hits("Tile.h", &format!("{OWN}{LATE}{structure}")).len(), 1);
    }

    #[test]
    fn generated_include_requires_matching_top_level_evidence() {
        for prefix in [
            format!("{LATE}{OWN}"),
            format!("#include \"Other.generated.h\"\n{LATE}"),
            format!("#include \"Dir/Tile.generated.h\"\n{LATE}"),
            format!("#include \"<Tile.generated.h>\"\n{LATE}"),
            format!("{OWN}// {LATE}/* {LATE} */\n"),
            format!("{OWN}auto s=R\"x(\n{LATE})x\";\n"),
            format!("{OWN}#if 0\n{LATE}#endif\n"),
            format!("#if FLAG\n{OWN}#endif\n{LATE}"),
            format!("{OWN}#if 0\n{LATE}"),
            format!("{OWN}#include MACRO\n"),
            format!("{OWN}#include \"unfinished\n"),
        ] {
            assert_eq!(
                hits("Tile.h", &format!("{prefix}{CLASS}")).len(),
                0,
                "{prefix}"
            );
        }
        for tail in [
            "UCLASS()\nclass UTile {\n",
            "// UCLASS()\n",
            "UCLASS()\nclass UTile;\nclass Unrelated {};\n",
            "#if 0\nUCLASS()\nclass UTile {};\n#endif\n",
        ] {
            assert_eq!(
                hits("Tile.h", &format!("{OWN}{LATE}{tail}")).len(),
                0,
                "{tail}"
            );
        }
        assert_eq!(hits("Tile.cpp", &format!("{OWN}{LATE}{CLASS}")).len(), 0);
    }
}
