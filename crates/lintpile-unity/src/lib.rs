//! Unity project and target evidence for consumers such as architecture checks.
use lintpile_core::LintpileConfig;
use lintpile_resolution::resolution;
pub mod references;
mod unity;
pub mod unity_assemblies;
pub mod unity_scripts;

pub fn unity_exclusion_candidate(path: &camino::Utf8Path) -> bool {
    let mut parts = path.iter();
    path.extension() == Some("asmdef")
        && matches!(parts.next(), Some("Assets" | "Packages"))
        && parts.any(|part| part.ends_with('~'))
}

pub fn ignored_assembly(path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
    unity_exclusion_candidate(path)
        && config.targets.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("unity")
                && lintpile_core::version::unity_release(value).is_some()
        })
}
