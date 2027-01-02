//! Match only positive witnesses in the same snapshot. A missing summary may
//! mean a filtered path, a sparse checkout or an incomplete submission.
use super::{Asset, Project, LINTER_NAME, YY};
use camino::Utf8Path;
use jsonc_parser::parse_to_serde_value;
use lintpile_core::{
    Confidence, Diagnostic, Hint, LintpileConfig, Location, RuleCategory, Severity, SnapshotFiles,
    WorkspaceAnalysis, WorkspaceContext,
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(super) const NAME: &str = "gamemaker/resource-name";
pub(super) const CASE: &str = "gamemaker/resource-path-case";

pub(super) fn active(config: &LintpileConfig) -> bool {
    [NAME, CASE]
        .into_iter()
        .any(|id| config.effective_severity(id, Severity::Warning).is_some())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    resource_type: String,
    resource_version: String,
    name: String,
}

fn extension(path: &Utf8Path, expected: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

// Git uses forward slashes on Windows; working scans can use native separators.
pub(super) fn portable(path: &Utf8Path) -> String {
    path.as_str().replace(std::path::MAIN_SEPARATOR, "/")
}

fn folded(path: &Utf8Path) -> String {
    portable(path).to_ascii_lowercase()
}

pub(super) fn analyze(ctx: &WorkspaceContext, config: &LintpileConfig) -> WorkspaceAnalysis {
    let mut result = WorkspaceAnalysis::default();
    if !active(config)
        || !ctx
            .files
            .iter()
            .any(|file| extension(&file.rel_path, "yyp"))
    {
        return result;
    }
    let files = SnapshotFiles::new(ctx, config, |path| {
        (extension(path, "yy") || extension(path, "yyp")).then_some(path)
    });
    // A second spelling, duplicate summary or link is not a unique witness.
    let mut candidates = BTreeMap::new();
    if config.effective_severity(CASE, Severity::Warning).is_some() {
        for file in &ctx.files {
            if extension(&file.rel_path, "yy") {
                candidates
                    .entry(folded(&file.rel_path))
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(file.rel_path.as_path()));
            }
        }
    }
    let mut names = BTreeMap::new();
    for file in &ctx.files {
        let manifest = file.rel_path.as_path();
        if !extension(manifest, "yyp") {
            continue;
        }
        let Some(root) = manifest.parent() else {
            continue;
        };
        let Some(text) = result.require(
            manifest,
            "gamemaker.project-text.v1",
            files.text(manifest).ok(),
        ) else {
            continue;
        };
        let Ok(project) = parse_to_serde_value::<Project>(&text, &YY) else {
            continue;
        };
        if project.kind != "GMProject" || project.version != "2.0" {
            continue;
        }
        for (index, resource) in project.resources.iter().enumerate() {
            let id = &resource.id;
            let Some(actual) = resolve(root, id, &files, &candidates) else {
                continue;
            };
            let name = names.entry(actual).or_insert_with(|| {
                let text = result.require(
                    actual,
                    "gamemaker.resource-text.v1",
                    files.text(actual).ok(),
                )?;
                let desc = parse_to_serde_value::<Identity>(&text, &YY).ok()?;
                (desc.resource_version == "2.0"
                    && desc.resource_type.starts_with("GM")
                    && !desc.name.is_empty())
                .then_some(desc.name)
            });
            let Some(name) = name else { continue };
            if let Some(hit) = mismatch(manifest, index, id, actual, name) {
                result.diagnostics.push(hit);
            }
        }
    }
    result
}

fn resolve<'a>(
    root: &Utf8Path,
    id: &Asset,
    files: &SnapshotFiles<'a>,
    candidates: &BTreeMap<String, Option<&'a Utf8Path>>,
) -> Option<&'a Utf8Path> {
    // Never interpret absolute paths or traversal as project-relative references.
    if id.name.is_empty()
        || id.path.contains([':', '\\'])
        || id
            .path
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    let requested = root.join(&id.path);
    let actual = if let Ok(found) = files.file(&requested) {
        // Borrow the stable snapshot path rather than the temporary join.
        found.rel_path.as_path()
    } else if let Some(Some(path)) = candidates.get(&folded(&requested))
        && path.starts_with(root)
    {
        *path
    } else {
        return None;
    };
    if !extension(actual, "yy") {
        return None;
    }
    Some(actual)
}

fn mismatch(
    manifest: &Utf8Path,
    index: usize,
    id: &Asset,
    actual: &Utf8Path,
    name: &str,
) -> Option<Diagnostic> {
    let relative = actual.strip_prefix(manifest.parent()?).ok()?;
    let (rule, message, hint) = match (relative == Utf8Path::new(&id.path), name == id.name) {
        (true, false) => {
            // rule-source: gamemaker/resource-name lookup
            (
                NAME,
                format!(
                    "resources[{index}] registers {:?}, but {:?} declares {name:?}",
                    id.name, id.path
                ),
                "Reconcile the resource name and descriptor after a rename or merge.",
            )
        }
        (false, true) => {
            // rule-source: gamemaker/resource-path-case lookup
            let observed = portable(relative);
            (
                    CASE,
                    format!("resources[{index}] uses {:?}, but the observed path for {name:?} is {observed:?}", id.path),
                    "Match the exact path casing for case-sensitive builds.",
                )
        }
        _ => return None,
    };
    Some(
        Diagnostic::new(
            rule,
            LINTER_NAME,
            Severity::Warning,
            message,
            Location::file(portable(manifest)),
        )
        .with_confidence(Confidence::High)
        .with_category(RuleCategory::Correctness)
        .with_related(
            Location::file(portable(actual)),
            "Observed GameMaker resource",
        )
        .with_hint(Hint::new(hint)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameMakerLinter;
    use lintpile_core::{Inventory, Linter, RuleSeverityOverride};
    use lintpile_test_support::workspace;

    const GAME: &str = r#"{"resourceType":"GMProject","resourceVersion":"2.0","resources":[{"id":{"name":"Ship","path":"objects/Ship.yy"}}]}"#;
    const SHIP: &str = r#"{"resourceType":"GMObject","resourceVersion":"2.0","name":"Ship"}"#;

    #[test]
    fn project_local_evidence_only() {
        let config = LintpileConfig::default();
        let check = |descriptor: &str, body: &str| {
            let snapshot = workspace([
                ("a/game.yyp", GAME.as_bytes().to_vec()),
                (descriptor, body.as_bytes().to_vec()),
                (
                    "b/objects/Ship.yy",
                    SHIP.replace("Ship", "Other").into_bytes(),
                ),
            ]);
            GameMakerLinter.check_workspace(&snapshot, &config)
        };
        let stale = SHIP.replace("Ship", "Boat");
        let hit = check("a/objects/Ship.yy", &stale);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].rule_id, NAME);
        assert_eq!(hit[0].related[0].location.path, "a/objects/Ship.yy");
        let case = check("a/Objects/ship.yy", SHIP);
        assert_eq!(case.len(), 1);
        assert_eq!(case[0].rule_id, CASE);
        for (path, body) in [
            ("a/objects/Ship.yy", SHIP),
            ("a/other/Ship.yy", &stale),
            ("a/objects/ship.yy", &stale),
            ("a/objects/Ship.yy", &stale.replace("2.0", "3.0")),
            ("a/objects/Ship.yy", "{"),
        ] {
            assert_eq!(check(path, body), Vec::new());
        }
    }

    #[test]
    fn conflicting_candidates_and_unavailable_inputs_are_not_renames() {
        let mut config = LintpileConfig::default();
        let mut ctx = workspace([
            ("game.yyp", GAME.as_bytes().to_vec()),
            ("objects/ship.yy", SHIP.as_bytes().to_vec()),
            ("objects/SHIP.yy", SHIP.as_bytes().to_vec()),
        ]);
        assert_eq!(analyze(&ctx, &config).diagnostics, Vec::new());
        ctx.files.pop();
        config.rules.insert(CASE.into(), RuleSeverityOverride::Off);
        assert_eq!(analyze(&ctx, &config).diagnostics, Vec::new());
        assert!(GameMakerLinter.needs_workspace_manifest(Utf8Path::new("game.yyp"), &config));
        config.rules.remove(CASE);
        ctx.files[1].metadata.is_symlink = true;
        let analysis = analyze(&ctx, &config);
        assert_eq!(analysis.inventory, Inventory::Partial);
        assert_eq!(analysis.diagnostics, Vec::new());
        for id in [CASE, NAME] {
            config.rules.insert(id.into(), RuleSeverityOverride::Off);
        }
        assert!(!GameMakerLinter.needs_workspace_manifest(Utf8Path::new("game.yyp"), &config));
        assert_eq!(analyze(&ctx, &config).inventory, Inventory::Complete);
    }
}
