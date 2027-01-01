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
            "rs", "c", "inl", "cs", "ts", "tsx", "js", "jsx", "json", "toml", "yaml", "yml", "xml",
            "ini", "cfg", "md", "txt", "uplugin", "uproject", "tscn", "tres",
        ];
        const SCRIPTS: &[&str] = &[
            "py", "gd", "gml", "bff", "sh", "ps1", "lua", "mjs", "cjs", "mts", "cts",
        ];
        const SHADERS: &[&str] = &["hlsl", "ush", "usf", "shader"];
        const ASSETS: &[&str] = &[
            "uasset", "umap", "unity", "prefab", "meta", "png", "jpg", "jpeg", "tga", "dds", "wav",
            "ogg",
        ];
        if lintpile_core::fs::is_cpp_extension(ext) {
            return Some(Self::Text);
        }
        [
            (Self::Text, TEXT),
            (Self::Script, SCRIPTS),
            (Self::Shader, SHADERS),
            (Self::Asset, ASSETS),
        ]
        .into_iter()
        .find_map(|(kind, extensions)| {
            extensions
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
                .then_some(kind)
        })
    }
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
