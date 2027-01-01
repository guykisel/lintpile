//! C++ patterns embedded by the smells linter without linking native Unreal analyzers.

pub const RULE_FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/rules.rs"));
