/// Built-in YAML rule packs embedded directly into the binary so a single vendored executable
/// works in Perforce/CI with zero external rule files on disk.
pub(super) const RULE_FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/rules.rs"));
