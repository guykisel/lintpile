//! C++ patterns embedded by the smells linter without linking native Unreal analyzers.

pub const RULE_FILES: &[(&str, &str)] = &[
    ("unreal/unreal-cpp.yaml", include_str!("unreal-cpp.yaml")),
    (
        "unreal/unimplemented.yaml",
        include_str!("unimplemented.yaml"),
    ),
];
