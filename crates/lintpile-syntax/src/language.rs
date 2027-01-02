//! Language selection for both evaluation and missing-target coverage.
use crate::{FileGrammar, SyntaxNode};
use ast_grep_core::Language;
use ast_grep_language::{LanguageExt, SupportLang};
use camino::Utf8Path;
use lintpile_core::{file_id::SourceSuffix, FileContext, LintpileConfig};

// Tiled uses .tsx for XML tilesets. A bare <tileset /> can also be valid JSX.
pub fn is_xml_tsx(path: &Utf8Path, text: &str) -> bool {
    SourceSuffix::from_path(path) == Some(SourceSuffix::Tsx)
        && text
            .trim_start_matches('\u{feff}')
            .trim_start()
            .strip_prefix("<?xml")
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

/// Language evidence available even when source bytes cannot be read.
pub fn path_language(path: &Utf8Path, config: &LintpileConfig) -> Option<SupportLang> {
    if matches!(
        path.extension(),
        Some("script" | "gui_script" | "render_script")
    ) && config
        .targets
        .keys()
        .any(|key| key.eq_ignore_ascii_case("defold"))
    {
        return Some(SupportLang::Lua);
    }
    // Keep Python entry points in step with text coverage and clone selection,
    // even on hosts where .pyw is not a native script association. Leave the
    // grammar registry's additional inputs (e.g. stubs) intact.
    if SourceSuffix::from_path(path) == Some(SourceSuffix::Python) {
        return Some(SupportLang::Python);
    }
    SupportLang::from_path(path.as_std_path())
}

/// Resolves the `tree-sitter` language for a file, upgrading ambiguous `.h` headers
/// to `Cpp` when C++/Unreal syntax or `[targets]` indicate C++.
pub fn detect_ast_lang(ctx: &FileContext, config: &LintpileConfig) -> Option<SupportLang> {
    select(&ctx.rel_path, ctx.text()?, config, None, || {
        ctx.parse(FileGrammar(SupportLang::Cpp))
            .is_some_and(|tree| cpp_evidence(&tree.root()))
    })
}

pub fn detect_with_target(
    rel_path: &Utf8Path,
    text: &str,
    config: &LintpileConfig,
    additional: Option<&str>,
) -> Option<SupportLang> {
    select(rel_path, text, config, additional, || {
        cpp_evidence(&SupportLang::Cpp.ast_grep(text).root())
    })
}

fn select(
    rel_path: &Utf8Path,
    text: &str,
    config: &LintpileConfig,
    additional: Option<&str>,
    cpp_header: impl FnOnce() -> bool,
) -> Option<SupportLang> {
    if is_xml_tsx(rel_path, text) {
        return None;
    }
    let lang = path_language(rel_path, config).or_else(|| {
        if rel_path.extension().is_some() {
            return None;
        }
        let mut words = text.lines().next()?.strip_prefix("#!")?.split_whitespace();
        let executable = Utf8Path::new(words.next()?).file_name()?;
        let interpreter = if executable == "env" {
            words.find(|word| *word != "-S")?
        } else {
            executable
        };
        match interpreter {
            "bash" | "sh" => Some(SupportLang::Bash),
            "python" | "python3" => Some(SupportLang::Python),
            name if name.strip_prefix("python3.").is_some_and(|version| {
                version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            }) =>
            {
                Some(SupportLang::Python)
            }
            "lua" => Some(SupportLang::Lua),
            _ => None,
        }
    })?;
    if lang == SupportLang::C
        && rel_path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("h"))
        && (config.targets.keys().any(|name| cpp_target(name))
            || additional.is_some_and(cpp_target)
            || (may_have_cpp(text) && cpp_header()))
    {
        return Some(SupportLang::Cpp);
    }
    Some(lang)
}

fn cpp_target(name: &str) -> bool {
    name.eq_ignore_ascii_case("cpp") || name.eq_ignore_ascii_case("unreal")
}

// Negative filter only. Keep ordinary C headers out of the C++ parser
// (and leave their FileContext parse slot available for C).
fn may_have_cpp(text: &str) -> bool {
    [
        "class",
        "namespace",
        "template",
        "nullptr",
        "::",
        "public",
        "private",
        "protected",
        "catch",
        "UCLASS",
        "USTRUCT",
        "GENERATED_BODY",
    ]
    .iter()
    .any(|marker| text.contains(marker))
}

// A successful parse alone cannot distinguish the dialects. Use concrete
// C++ grammar tokens even in recovered headers, never the text of comments,
// literal contents or a larger identifier. Reuse the tree for C++ rules.
fn cpp_evidence(root: &SyntaxNode<'_>) -> bool {
    root.dfs().any(|node| {
        if node.is_missing() {
            return false;
        }
        match node.kind().as_ref() {
            "class" | "namespace" | "template" | "nullptr" | "::" | "access_specifier"
            | "catch_clause" => true,
            "identifier" | "type_identifier" => matches!(
                node.text().as_ref(),
                "UCLASS" | "USTRUCT" | "GENERATED_BODY"
            ),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_entry_points_are_distinct_from_other_grammar_inputs() {
        let cfg = LintpileConfig::default();
        for path in ["tool.py", "tool.PY", "tool.pyw", "tool.PyW"] {
            assert_eq!(SourceSuffix::from_path(path), Some(SourceSuffix::Python));
            assert_eq!(
                path_language(Utf8Path::new(path), &cfg),
                Some(SupportLang::Python)
            );
        }
        let stub = Utf8Path::new("tool.pyi");
        assert_eq!(SourceSuffix::from_path(stub), None);
        assert_eq!(path_language(stub, &cfg), Some(SupportLang::Python));
        for path in ["tool.pyz", "tool.pyw.bak", "tool.gyp", "tool.txt"] {
            assert_eq!(SourceSuffix::from_path(path), None);
            assert_eq!(path_language(Utf8Path::new(path), &cfg), None);
        }
    }

    #[test]
    fn header_routes_use_cpp_tokens_not_marker_substrings() {
        let mut config = LintpileConfig::default();
        let route = |text: &str, cfg: &LintpileConfig| {
            let ctx =
                FileContext::from_bytes("Game.h".into(), "Game.h".into(), text.as_bytes().to_vec());
            let lang = detect_ast_lang(&ctx, cfg);
            assert_eq!(lang, detect_with_target(&ctx.rel_path, text, cfg, None));
            lang
        };
        for text in [
            "class/**/Game {};",
            "class\nGame {};",
            "namespace\tGame {}",
            "template /* T */ <typename T> void run(T);",
            "void run(){ game::tick(); }",
            "void *p = nullptr;",
            "struct X { public : int n; };",
            "struct X { private: int n; };",
            "struct X { protected: int n; };",
            "UCLASS()",
            "USTRUCT()",
            "GENERATED_BODY()",
            "inline void tick() { try { throw 1; } catch (...) {} }",
        ] {
            assert_eq!(route(text, &config), Some(SupportLang::Cpp), "{text}");
        }
        for text in [
            "// class Game",
            "/* public: UCLASS() */ int n;",
            r#"const char* s = "namespace :: nullptr";"#,
            "int subclass = 1, myUSTRUCT = 2, nullptr_count = 3;",
            r#"const char *p = R"delim(class :: UCLASS)delim";"#,
            "int n;",
        ] {
            assert_eq!(route(text, &config), Some(SupportLang::C), "{text}");
        }
        for target in ["Cpp", "unREAL"] {
            assert_eq!(
                detect_with_target(Utf8Path::new("Game.h"), "int n;", &config, Some(target)),
                Some(SupportLang::Cpp)
            );
            config.targets.insert(target.into(), "1".into());
            assert_eq!(route("int n;", &config), Some(SupportLang::Cpp));
            config.targets.clear();
        }
    }
}
