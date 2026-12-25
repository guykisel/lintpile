/// Built-in YAML rule packs embedded directly into the binary so a single vendored executable
/// works in Perforce/CI with zero external rule files on disk.
pub(super) const RULE_FILES: &[(&str, &str)] = &[
    (
        "ai-smells/rust-smells.yaml",
        include_str!("rust-smells.yaml"),
    ),
    ("ai-smells/cpp-smells.yaml", include_str!("cpp-smells.yaml")),
    (
        "ai-smells/csharp-smells.yaml",
        include_str!("csharp-smells.yaml"),
    ),
    (
        "ai-smells/python-smells.yaml",
        include_str!("python-smells.yaml"),
    ),
    ("ai-smells/js-smells.yaml", include_str!("js-smells.yaml")),
    ("ai-smells/ts-smells.yaml", include_str!("ts-smells.yaml")),
    (
        "ai-smells/bash-smells.yaml",
        include_str!("bash-smells.yaml"),
    ),
    ("ai-smells/lua-smells.yaml", include_str!("lua-smells.yaml")),
];
