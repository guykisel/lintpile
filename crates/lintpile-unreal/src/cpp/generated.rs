//! UHT compares the include spelling with this header's generated filename.
use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, RuleCategory, Severity, Span};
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
                ctx.location(span),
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
    fn interface_header_uses_include_order_but_not_class_field_policy() {
        let interface = "UINTERFACE(MinimalAPI)\nclass UTile : public UInterface { GENERATED_BODY() };\nclass ITile { GENERATED_BODY() };\n";
        let source = format!("{OWN}{LATE}{interface}");
        let ds = hits("Tile.h", &source);
        assert_eq!(ds.len(), 1);
        let span = ds[0].location.span.unwrap();
        assert_eq!(&source[span.start..span.end], LATE.trim());
        for prefix in [
            format!("{LATE}{OWN}"),
            format!("{OWN}#if FLAG\n{LATE}#endif\n"),
            format!("#include \"Other.generated.h\"\n{LATE}"),
        ] {
            assert_eq!(hits("Tile.h", &format!("{prefix}{interface}")).len(), 0);
        }

        // A synthetic member distinguishes the built-in interface from an explicit
        // project opt-in to the existing reflected class field policy.
        let ctx = FileContext::from_bytes(
            "Tile.h".into(),
            "Tile.h".into(),
            source
                .replacen("GENERATED_BODY()", "GENERATED_BODY() UObject* Item;", 1)
                .into_bytes(),
        );
        let mut cfg = LintpileConfig::default();
        let ids = |cfg: &LintpileConfig| {
            check_cpp_file(&ctx, cfg)
                .into_iter()
                .map(|d| d.rule_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&cfg), ["unreal/cpp-generated-include-order"]);
        cfg.linters
            .unreal
            .aliases
            .reflected_type_macros
            .push("UINTERFACE".into());
        assert_eq!(
            ids(&cfg),
            [
                "unreal/cpp-generated-include-order",
                "unreal/cpp-raw-uobject-member"
            ]
        );
    }

    #[test]
    fn interface_does_not_change_field_ownership_in_a_mixed_header() {
        let source = format!(
            "{OWN}{LATE}UINTERFACE()\n\
             class GAME_API UTile : public UInterface {{ GENERATED_BODY() }};\n\
             class ITile {{ GENERATED_BODY() UObject* Companion; }};\n\
             UCLASS()\nclass UBoard : public UObject {{ GENERATED_BODY() UObject* Tile; }};\n"
        );
        let ctx =
            FileContext::from_bytes("Tile.h".into(), "Tile.h".into(), source.as_bytes().to_vec());
        let ds = check_cpp_file(&ctx, &LintpileConfig::default());
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].rule_id, "unreal/cpp-generated-include-order");
        assert_eq!(ds[1].rule_id, "unreal/cpp-raw-uobject-member");
        let span = ds[1].location.span.unwrap();
        assert_eq!(&source[span.start..span.end], "UObject* Tile;");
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
            "UINTERFACE()\nstruct FTile {};\n",
            "UINTERFACE()\nclass UTile;\nclass ITile {};\n",
            "// UINTERFACE()\nclass UTile {};\n",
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
