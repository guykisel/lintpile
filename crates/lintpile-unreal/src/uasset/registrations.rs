//! Bind exact, selected providers, never read paths from the editor export.
use camino::Utf8Path;
use lintpile_core::{
    config::PackageRegistrations, LintpileConfig, SnapshotFiles, WorkspaceAnalysis,
    WorkspaceContext,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const REGISTRATION_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    version: u32,
    engine: String,
    revision: String,
    bindings: Vec<Binding>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    path: String,
    package: String,
}

fn relative(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn verified<'a>(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    expected: &PackageRegistrations,
    candidates: &BTreeMap<&'a Utf8Path, String>,
) -> Option<BTreeSet<&'a Utf8Path>> {
    if !relative(&expected.path)
        || expected.engine.trim().is_empty()
        || expected.revision.trim().is_empty()
    {
        return None;
    }
    let input = Utf8Path::new(&expected.path);
    let files = SnapshotFiles::new(ctx, config, |path| {
        (path == input || candidates.contains_key(path)).then_some(path)
    });
    let json = files.text(input).ok()?;
    if !json.trim_start().starts_with('{') {
        return None;
    }
    let export: Export = serde_json::from_str(&json).ok()?;
    if export.version != REGISTRATION_VERSION
        || export.engine != expected.engine
        || export.revision != expected.revision
    {
        return None;
    }
    let mut seen = BTreeSet::new();
    for binding in export.bindings {
        let path = Utf8Path::new(&binding.path);
        let (selected, name) = candidates.get_key_value(path)?;
        if !relative(&binding.path)
            || binding.package != *name
            || !super::registry::saved_package(name)
            || !seen.insert(*selected)
        {
            return None;
        }
        files.file(path).ok()?;
    }
    Some(seen)
}

pub(super) fn extend<'a>(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    result: &mut WorkspaceAnalysis,
    candidates: BTreeMap<&'a Utf8Path, String>,
    resolved: &mut BTreeMap<&'a Utf8Path, String>,
) {
    if candidates.is_empty() {
        return;
    }
    let registered = config
        .linters
        .unreal
        .package_registrations
        .as_ref()
        .and_then(|expected| {
            result.require(
                Utf8Path::new(&expected.path),
                "unreal/package-registrations/v1",
                verified(ctx, config, expected, &candidates),
            )
        })
        .unwrap_or_default();
    for (path, name) in candidates {
        if let Some(name) = result.require(
            path,
            "unreal/package-mount/v1",
            registered.contains(path).then_some(name),
        ) {
            resolved.insert(path, name);
        }
    }
}
