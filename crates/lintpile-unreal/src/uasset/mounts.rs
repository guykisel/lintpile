//! Conventional loose package identities within the supplied snapshot. A
//! descriptor names a potential content mount, not a runtime activation.
use camino::Utf8Path;
use lintpile_core::{LintpileConfig, WorkspaceAnalysis, WorkspaceContext, WorkspaceFileSummary};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Descriptor {
    file_version: u32,
    can_contain_content: bool,
    #[serde(default)]
    explicitly_loaded: bool,
}

fn content(path: &str) -> Option<(&str, &str)> {
    let (owner, tail) = path
        .strip_prefix("Content/")
        .map_or_else(|| path.split_once("/Content/"), |tail| Some(("", tail)))?;
    let file = Utf8Path::new(tail);
    if !super::is_uasset_path(file) {
        return None;
    }
    Some((
        owner,
        tail.strip_suffix(file.extension()?)?.strip_suffix('.')?,
    ))
}

fn project_tree(owner: &str) -> bool {
    !owner
        .split('/')
        .any(|part| part.eq_ignore_ascii_case("Plugins"))
        && !owner
            .rsplit('/')
            .next()
            .is_some_and(|part| part.eq_ignore_ascii_case("Engine"))
}

/// Map a project Content path only. A plugin needs independent mount evidence.
pub fn rel_path_to_game_package(path: &Utf8Path) -> Option<String> {
    let path = path.as_str().replace('\\', "/");
    let (owner, stem) = content(&path)?;
    project_tree(owner).then(|| format!("/Game/{stem}"))
}

#[derive(Clone, Copy)]
enum Mount<'a> {
    Conventional(&'a str),
    Explicit(&'a str),
}

fn plugin_mount<'a>(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    file: &'a WorkspaceFileSummary,
    counts: &BTreeMap<String, usize>,
) -> Option<Mount<'a>> {
    let name = file.rel_path.file_stem()?;
    if counts.get(&name.to_lowercase()) != Some(&1)
        || !crate::cook_list::component(name)
        || ["Game", "Engine", "Script", "Temp", "Memory"]
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(name))
    {
        return None;
    }
    let text = ctx.read_text(file, config)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).trim_start();
    if !text.starts_with('{') {
        return None;
    }
    let descriptor: Descriptor = serde_json::from_str(text).ok()?;
    if !matches!(descriptor.file_version, 1..=3) || !descriptor.can_contain_content {
        return None;
    }
    Some(if descriptor.explicitly_loaded {
        Mount::Explicit(name)
    } else {
        Mount::Conventional(name)
    })
}

/// Resolve providers before parsing headers so a bad duplicate cannot make
/// the other file appear unique. Read only descriptors next to selected content.
pub(super) fn identities<'a>(
    ctx: &'a WorkspaceContext,
    config: &LintpileConfig,
    result: &mut WorkspaceAnalysis,
) -> BTreeMap<&'a Utf8Path, String> {
    let mut descriptors = BTreeMap::<_, Vec<_>>::new();
    let mut counts = BTreeMap::new();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for file in &ctx.files {
        let path = &file.rel_path;
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("uplugin"))
        {
            let owner = path
                .parent()
                .unwrap_or(Utf8Path::new(""))
                .as_str()
                .replace('\\', "/");
            descriptors.entry(owner).or_default().push(file);
            let key = path.file_stem().unwrap_or_default().to_lowercase();
            *counts.entry(key).or_default() += 1;
        } else if super::is_uasset_path(path) {
            let normal = path.as_str().replace('\\', "/");
            if let Some((owner, stem)) = content(&normal) {
                groups
                    .entry(owner.to_owned())
                    .or_default()
                    .push((path.as_path(), stem.to_owned()));
            }
        }
    }
    let mut providers = BTreeMap::<String, Vec<_>>::new();
    let mut explicit = BTreeMap::<String, Vec<_>>::new();
    for (owner, files) in groups {
        let mount = match descriptors.get(&owner).map(Vec::as_slice) {
            None if project_tree(&owner) => Some(Mount::Conventional("Game")),
            Some([file]) => plugin_mount(ctx, config, file, &counts),
            _ => None,
        };
        for (path, stem) in files {
            if let Some(mount) = result.require(path, "unreal/package-mount/v1", mount) {
                let (index, root) = match mount {
                    Mount::Conventional(root) => (&mut providers, root),
                    Mount::Explicit(root) => (&mut explicit, root),
                };
                index
                    .entry(format!("/{root}/{stem}"))
                    .or_default()
                    .push(path);
            }
        }
    }
    let mut resolved = unique_providers(providers, result);
    let candidates = unique_providers(explicit, result);
    super::registrations::extend(ctx, config, result, candidates, &mut resolved);
    resolved
}

fn unique_providers<'a>(
    providers: BTreeMap<String, Vec<&'a Utf8Path>>,
    result: &mut WorkspaceAnalysis,
) -> BTreeMap<&'a Utf8Path, String> {
    let mut resolved = BTreeMap::new();
    for (name, paths) in providers {
        if let [path] = paths.as_slice() {
            resolved.insert(*path, name);
        } else {
            for path in paths {
                result.require::<()>(path, "unreal/package-identity/v1", None);
            }
        }
    }
    resolved
}
