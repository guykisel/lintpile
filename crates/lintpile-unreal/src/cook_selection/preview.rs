//! One printed instigator per listed package, never a complete root inventory.
use super::{
    diagnostics, differences, label, package, Instigator, Root, Scope, Selection, FORMAT_VERSION,
};
use lintpile_core::{Diagnostic, FileContext};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    version: u32,
    capture: String,
    planned: Scope,
    observed: Scope,
    allowed: Selection,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    package: String,
    instigator: String,
}

// The command-line selector remains portable. In a printed leaf, + is data.
fn printed(path: &str) -> bool {
    let Some((prefix, suffix)) = path.split_once('+') else {
        return package(path);
    };
    label(path)
        && package(prefix)
        && suffix
            .split('+')
            .all(|part| part.is_empty() || crate::cook_list::component(part))
}

fn requested(s: &Preview) -> Result<&str, &'static str> {
    let scope = &s.observed;
    if s.version != FORMAT_VERSION
        || s.planned != *scope
        || scope.target != "Windows"
        || !scope.engine.starts_with("5.9.")
        || !label(&scope.engine)
        || !label(&scope.revision)
        || !label(&scope.invocation)
        || s.capture.len() != 32
        || !s.capture.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Expected a matching UE 5.9 Windows CookList preview scope and capture ID");
    }
    let mut parts = scope.invocation.splitn(3, ':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(project), Some("single" | "normal"), Some(path))
            if label(project) && package(path) =>
        {
            Ok(path)
        }
        _ => Err("Expected project:mode:package CookList invocation"),
    }
}

fn compare(ctx: &FileContext, s: &Preview) -> Result<Vec<String>, &'static str> {
    let explicit = requested(s)?;
    let mut actual = Selection {
        roots: vec![],
        selected: vec![],
    };
    let mut edges = vec![];
    for row in &s.rows {
        let source = row.instigator.as_str();
        actual.selected.push(row.package.clone());
        match source.split_once(" -> ") {
            Some((
                parent,
                reason @ ("HardDependency"
                | "SoftDependency"
                | "StartupSoftObjectPath"
                | "Unsolicited"),
            )) if printed(parent) => {
                edges.push(Instigator {
                    from: parent.to_owned(),
                    to: row.package.clone(),
                    reason: reason.to_owned(),
                });
                continue;
            }
            Some((name, "CommandLineDirectory" | "ModifyCookDelegate" | "GameDefaultObject"))
                if label(name) => {}
            None if matches!(
                source,
                "StartupPackage" | "StartupSoftObjectPath" | "AssetManagerModifyCook"
            ) => {}
            None if source == "CommandLinePackage" && row.package == explicit => {}
            _ => return Err("Unsupported CookList instigator; check the native output format"),
        }
        actual.roots.push(Root {
            package: row.package.clone(),
            source: source.to_owned(),
        });
    }
    if !actual
        .roots
        .iter()
        .any(|r| r.source == "CommandLinePackage")
    {
        return Err("Missing explicit CookList package witness");
    }
    differences(
        ctx,
        &s.allowed.index(printed)?,
        &actual.index(printed)?,
        &edges,
    )
}

pub(crate) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    let result = serde_json::from_str(text)
        .map_err(|err| err.to_string())
        .and_then(|s| compare(ctx, &s).map_err(str::to_owned));
    diagnostics(ctx, result, "CookList preview: ")
}
