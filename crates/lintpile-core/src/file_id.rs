//! Snapshot-local file identification. Name and mode evidence never replaces
//! byte evidence or decides which grammar to use. No filesystem access.
use crate::FileContext;
mod assets;
pub use assets::ByteRoles;
pub use lintpile_formats::{Format, Gap};
use prek_identify::tags::{EXTENSIONS, NAMES, TAG_SET_TEXT};
use std::{borrow::Cow, path::Path};

/// Exact, case-sensitive special names like `Dockerfile` and `Cargo.lock`.
/// A text expectation, not a guarantee of readable UTF-8. Do not match name
/// fragments: `Dockerfile.bin` can be an arbitrary binary artifact.
pub fn has_text_name(path: &camino::Utf8Path) -> bool {
    path.file_name().is_some_and(|name| {
        NAMES
            .get(name)
            .is_some_and(|tags| TAG_SET_TEXT.is_subset(tags))
    })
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

fn tagged(key: &str, tag: &str) -> bool {
    EXTENSIONS
        .get(key)
        .is_some_and(|tags| tags.iter().any(|name| name == tag))
}

/// Markdown suffixes supported by the file and source checks.
pub fn is_markdown_extension(ext: &str) -> bool {
    tagged(&key(ext), "markdown")
}

/// Includes PowerShell module and data files, not just scripts.
pub fn is_powershell_extension(ext: &str) -> bool {
    tagged(&key(ext), "powershell")
}

/// Candidate C++ sources and headers, including ambiguous `.h`. The catalog's
/// broader `c++` tag also covers Objective-C++, inline files and modules.
pub fn is_cpp_extension(ext: &str) -> bool {
    let key = key(ext);
    matches!(&*key, "cpp" | "cc" | "cxx") || tagged(&key, "header")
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
            "py" | "pyw" => Some(Self::Python),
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

/// What to check before recommending a conversion. A signature can be a false
/// positive, and a statistical encoding guess is not a successful decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingHint {
    Format(Format),
    Guess(&'static str),
}

impl FileContext {
    /// A positive role, not a text/binary classification. A truncated tail
    /// does not make a recognized pixel array safe to normalize.
    pub fn has_raw_pixels(&self) -> bool {
        lintpile_formats::RawPixmap::probe(&self.bytes, None).is_ok()
    }

    /// Apply the same content sniffing to selected files and graph companions.
    pub fn is_binary_content(bytes: &[u8]) -> bool {
        content_inspector::inspect(bytes).is_binary()
    }

    /// Demand-driven: ordinary text checks need not consult a magic database.
    /// The engine passes no bytes for links and over-limit files.
    pub fn format_hint(&self) -> Result<Format, Gap> {
        if self.metadata.is_symlink || (self.bytes.is_empty() && self.is_binary) {
            return Err(Gap::Unavailable);
        }
        lintpile_formats::identify(Some(&self.bytes), Some(self.metadata.size))
    }
}

impl EncodingHint {
    /// For a complete, nonempty file which failed the UTF-8 requirement.
    /// Never guess from an unavailable or truncated sample.
    pub fn for_undecoded(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        if let Ok(format) = lintpile_formats::identify(Some(bytes), Some(bytes.len() as u64)) {
            return Some(Self::Format(format));
        }
        let mut detector = chardetng::EncodingDetector::new();
        detector.feed(bytes, true);
        Some(Self::Guess(detector.guess(None, true).name()))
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

#[cfg(test)]
mod content_tests {
    use super::*;

    #[test]
    fn unavailable_is_not_empty_and_suffix_is_not_a_decode() {
        let make = |bytes: &[u8]| {
            FileContext::from_bytes("game.plist".into(), "game.plist".into(), bytes.to_vec())
        };
        let mut ctx = make(b"");
        assert_eq!(ctx.format_hint(), Err(Gap::Empty));
        ctx.metadata.size = 100_000;
        ctx.is_binary = true;
        assert_eq!(ctx.format_hint(), Err(Gap::Unavailable));
        let mut ctx = make(b"bplist00\0\0");
        assert!(ctx.text().is_none());
        assert_eq!(ctx.format_hint().unwrap().name(), "binary property list");
        ctx.metadata.is_symlink = true;
        assert_eq!(ctx.format_hint(), Err(Gap::Unavailable));
        assert!(make(b"<?xml version=\"1.0\"?><plist/>").text().is_some());
    }
}
