//! Language selection for both evaluation and missing-target coverage.
use ast_grep_core::Language;
use ast_grep_language::SupportLang;
use camino::Utf8Path;
use lintpile_core::LintpileConfig;

// Tiled uses .tsx for XML tilesets. A bare <tileset /> can also be valid JSX.
pub(super) fn is_xml_tsx(path: &Utf8Path, text: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tsx"))
        && text
            .trim_start_matches('\u{feff}')
            .trim_start()
            .strip_prefix("<?xml")
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

/// Language evidence available even when source bytes cannot be read.
pub(super) fn path_language(path: &Utf8Path, config: &LintpileConfig) -> Option<SupportLang> {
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
    SupportLang::from_path(path.as_std_path())
}

/// Resolves the `tree-sitter` language for a file, upgrading ambiguous `.h` headers
/// to `Cpp` when C++/Unreal syntax or `[targets]` indicate C++.
pub(super) fn detect_ast_lang(
    rel_path: &Utf8Path,
    text: &str,
    config: &LintpileConfig,
) -> Option<SupportLang> {
    detect_with_target(rel_path, text, config, None)
}

pub(super) fn detect_with_target(
    rel_path: &Utf8Path,
    text: &str,
    config: &LintpileConfig,
    additional: Option<&str>,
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
        && (is_cpp_header(text, config) || additional.is_some_and(cpp_target))
    {
        return Some(SupportLang::Cpp);
    }
    Some(lang)
}

fn cpp_target(name: &str) -> bool {
    name.eq_ignore_ascii_case("cpp") || name.eq_ignore_ascii_case("unreal")
}

fn is_cpp_header(text: &str, config: &LintpileConfig) -> bool {
    const CPP_HEADER_MARKERS: &[&str] = &[
        "class ",
        "namespace ",
        "using namespace",
        "template<",
        "template <",
        "UCLASS",
        "USTRUCT",
        "GENERATED_BODY",
        "nullptr",
        "public:",
        "private:",
        "protected:",
        "::",
    ];
    config.targets.keys().any(|k| cpp_target(k))
        || CPP_HEADER_MARKERS.iter().any(|m| text.contains(m))
}
