//! Facts about exact filenames and final extensions (without the dot), not parser selection,
//! executable permissions or evidence about the bytes. No filesystem access.
use file_identify::{
    extensions::{get_extension_tags, get_name_tags},
    Tag,
};
use std::{borrow::Cow, path::Path};

/// Exact, case-sensitive special names like `Dockerfile` and `Cargo.lock`.
/// A text expectation, not a guarantee of readable UTF-8. Do not match name
/// fragments: `Dockerfile.bin` can be an arbitrary binary artifact.
pub fn has_text_name(path: &camino::Utf8Path) -> bool {
    path.file_name()
        .is_some_and(|name| get_name_tags(name).contains(Tag::TEXT))
}

// Use the exact extension table, not merged filename tags: e.g. Dockerfile.rs
// also has a Dockerfile tag. Preserve ASCII case folding even for Unicode paths.
fn key(ext: &str) -> Cow<'_, str> {
    if ext.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(ext.to_ascii_lowercase())
    } else {
        Cow::Borrowed(ext)
    }
}

/// Markdown suffixes supported by the file and source checks.
pub fn is_markdown_extension(ext: &str) -> bool {
    get_extension_tags(&key(ext)).contains("markdown")
}

/// Includes PowerShell module and data files, not just scripts.
pub fn is_powershell_extension(ext: &str) -> bool {
    get_extension_tags(&key(ext)).contains("powershell")
}

/// Candidate C++ sources and headers, including ambiguous `.h`. The catalog's
/// broader `c++` tag also covers Objective-C++, inline files and modules.
pub fn is_cpp_extension(ext: &str) -> bool {
    let key = key(ext);
    matches!(&*key, "cpp" | "cc" | "cxx") || get_extension_tags(&key).contains("header")
}

/// Conventional source suffixes shared by text coverage and clone selection.
/// A match does not imply that a grammar exists or that a rule applies. In
/// particular, `.h` can be C or C++ and `.tsx` can be a Tiled XML tileset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceSuffix {
    C,
    CppCandidate,
    CSharp,
    Rust,
    JavaScript,
    Jsx,
    TypeScript,
    Tsx,
    Python,
    GdScript,
    Lua,
    Sh,
    Ps1,
}

impl SourceSuffix {
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        Self::from_extension(path.as_ref().extension()?.to_str()?)
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        // Use literal suffixes where language tags would also select different
        // inputs (e.g. Python build descriptions, C# scripts, JS modules).
        match &*key(ext) {
            "c" => Some(Self::C),
            "cs" => Some(Self::CSharp),
            "rs" => Some(Self::Rust),
            "js" => Some(Self::JavaScript),
            "jsx" => Some(Self::Jsx),
            "ts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "py" => Some(Self::Python),
            "gd" => Some(Self::GdScript),
            "lua" => Some(Self::Lua),
            "sh" => Some(Self::Sh),
            "ps1" => Some(Self::Ps1),
            other if is_cpp_extension(other) => Some(Self::CppCandidate),
            _ => None,
        }
    }
}

/// Plain configuration suffixes only: the broader YAML and JSON tags also
/// cover encrypted YAML and notebooks, not accepted rule sources or configs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigSuffix {
    Json,
    Toml,
    Yaml,
}

impl ConfigSuffix {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match &*key(ext) {
            "json" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camino::Utf8Path;

    #[test]
    fn catalog_aliases_do_not_expand_the_parser_or_script_contracts() {
        for name in ["a.h", "a.HH", "a.hpp", "a.hXx", "a.CPP", "a.cc", "a.cxx"] {
            assert_eq!(
                SourceSuffix::from_path(name),
                Some(SourceSuffix::CppCandidate),
                "{name}"
            );
        }
        for name in [
            ".hh", "a.hh.bak", "a.inl", "a.mm", "a.cppm", "a.csx", "a.gyp", "a.mjs",
        ] {
            assert_eq!(SourceSuffix::from_path(name), None, "{name}");
        }
        for ext in ["ps1", "PsM1", "psd1"] {
            assert!(is_powershell_extension(ext));
            assert_eq!(SourceSuffix::from_extension(ext).is_some(), ext == "ps1");
        }
        assert!(!is_powershell_extension("ps1xml"));
        for ext in ["ipynb", "geojson", "eyaml", "yamlld"] {
            assert_eq!(ConfigSuffix::from_extension(ext), None);
        }
        assert_eq!(
            ConfigSuffix::from_extension("YML"),
            Some(ConfigSuffix::Yaml)
        );
        assert_eq!(
            ConfigSuffix::from_extension("Yaml"),
            Some(ConfigSuffix::Yaml)
        );
    }

    #[test]
    fn exact_names_and_final_suffixes_are_independent() {
        assert!(has_text_name(Utf8Path::new("tools/Dockerfile")));
        for path in [
            "DOCKERFILE",
            "Dockerfile/tool",
            "Dockerfile.rs",
            "Dockerfile.bin",
        ] {
            assert!(!has_text_name(Utf8Path::new(path)), "{path}");
        }
        assert_eq!(
            SourceSuffix::from_path("Dockerfile.rs"),
            Some(SourceSuffix::Rust)
        );
        assert!(!is_markdown_extension("mar\u{212a}down"));
    }
}
