//! Embedded Unreal patterns for YAML builds without the native Unreal analyzer.

pub const RULE_FILES: &[(&str, &str)] = &[(
    "unreal/unreal-cpp.yaml",
    include_str!("unreal/unreal-cpp.yaml"),
)];
