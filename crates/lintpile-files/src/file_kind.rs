use lintpile_core::{
    file_id::{is_markdown_extension, ConfigSuffix, SourceSuffix},
    FileContext,
};
use typed_path::Utf8WindowsPath;

/// Expected text encoding and executable mode are independent policies.
/// Scripts may be executable, and assets need not be UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    Text,
    Script,
    /// Shader source needs text coverage but does not opt into executable advice.
    Shader,
    Asset,
}

impl FileKind {
    pub(super) fn from_extension(ext: &str) -> Option<Self> {
        const TEXT: &[&str] = &[
            "inl", "xml", "ini", "cfg", "txt", "uplugin", "uproject", "tscn", "tres",
        ];
        const SCRIPTS: &[&str] = &["gml", "bff", "mjs", "cjs", "mts", "cts"];
        const SHADERS: &[&str] = &["hlsl", "ush", "usf", "shader"];
        const ASSETS: &[&str] = &[
            "uasset", "umap", "unity", "prefab", "meta", "png", "jpg", "jpeg", "tga", "dds", "wav",
            "ogg",
        ];
        if let Some(source) = SourceSuffix::from_extension(ext) {
            return Some(match source {
                SourceSuffix::Python
                | SourceSuffix::GdScript
                | SourceSuffix::Sh
                | SourceSuffix::Ps1
                | SourceSuffix::Lua => Self::Script,
                SourceSuffix::Rust
                | SourceSuffix::C
                | SourceSuffix::CppCandidate
                | SourceSuffix::CSharp
                | SourceSuffix::TypeScript
                | SourceSuffix::Tsx
                | SourceSuffix::JavaScript
                | SourceSuffix::Jsx => Self::Text,
            });
        }
        if ConfigSuffix::from_extension(ext).is_some() || is_markdown_extension(ext) {
            return Some(Self::Text);
        }
        [
            (Self::Text, TEXT),
            (Self::Script, SCRIPTS),
            (Self::Shader, SHADERS),
            (Self::Asset, ASSETS),
        ]
        .into_iter()
        .find_map(|(kind, extensions)| matches_name(ext, extensions).then_some(kind))
    }
}

fn matches_name(value: &str, names: &[&str]) -> bool {
    names.iter().any(|name| value.eq_ignore_ascii_case(name))
}

/// Documentation and test conventions, not a guarantee about the contents.
/// Accept either separator in this heuristic, never in filesystem lookups.
pub(super) fn is_example_path(ctx: &FileContext) -> bool {
    let path = Utf8WindowsPath::new(ctx.rel_path.as_str());
    ctx.is_markdown()
        || is_test_file(path)
        || path
            .parent()
            .is_some_and(|dir| dir.iter().any(is_example_directory))
}

fn is_test_file(path: &Utf8WindowsPath) -> bool {
    // Only a marker immediately before the final extension, not file.test or file.test.ts.bak.
    path.extension().is_some()
        && path
            .file_stem()
            .is_some_and(|stem| has_suffix(stem, &["test", "spec"]))
}

fn has_suffix(name: &str, suffixes: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, suffix)| matches_name(suffix, suffixes))
}

fn is_example_directory(part: &str) -> bool {
    const NAMES: &[&str] = &[
        "docs",
        "test",
        "tests",
        "fixtures",
        "__tests__",
        "__fixtures__",
    ];
    matches_name(part, NAMES) || has_suffix(part, &["tests"])
}

#[cfg(test)]
mod tests {
    use super::FileKind;

    #[test]
    fn extension_policy_distinguishes_scripts_assets_and_unknowns() {
        for (ext, expected) in [
            ("Hxx", Some(FileKind::Text)),
            ("PS1", Some(FileKind::Script)),
            ("uAsset", Some(FileKind::Asset)),
            ("unknown", None),
        ] {
            assert_eq!(FileKind::from_extension(ext), expected);
        }
    }
}
