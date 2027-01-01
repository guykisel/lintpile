//! Resolve dependencies using only the manifests in the selected snapshot.
pub(super) mod default_run;

use super::{
    BTreeMap, BTreeSet, Domain, ModuleDepInfo, ModuleInventory, Utf8PathBuf, WorkspaceContext,
};
use camino::{Utf8Component, Utf8Path};
use serde::Deserialize;

type Dependencies = BTreeMap<String, toml::Value>;

#[derive(Deserialize)]
struct Manifest {
    package: Option<Package>,
    workspace: Option<Workspace>,
    #[serde(default)]
    dependencies: Dependencies,
    #[serde(default, rename = "build-dependencies")]
    build_dependencies: Dependencies,
}

#[derive(Deserialize)]
struct Workspace {
    #[serde(default)]
    dependencies: Dependencies,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    workspace: Option<String>,
}

pub(super) fn collect(
    ctx: &WorkspaceContext,
    config: &lintpile_core::LintpileConfig,
    inventory: &mut ModuleInventory,
) {
    let mut roots = BTreeMap::new();
    let mut members = Vec::new();
    for file in &ctx.files {
        let path = &file.rel_path;
        if path.file_name() != Some("Cargo.toml") {
            continue;
        }
        let Some(manifest) = ctx
            .read_text(file, config)
            .and_then(|text| toml::from_str::<Manifest>(&text).ok())
        else {
            inventory.partial = true;
            // An unavailable manifest could be a nearer workspace root. Never
            // resolve inherited dependencies through it to an outer workspace.
            roots.insert(
                path,
                Workspace {
                    dependencies: Dependencies::new(),
                },
            );
            continue;
        };
        if let Some(workspace) = manifest.workspace {
            roots.insert(path, workspace);
        }
        if let Some(package) = manifest.package {
            members.push((
                path,
                package,
                manifest
                    .dependencies
                    .into_iter()
                    .chain(manifest.build_dependencies),
            ));
        }
    }
    for (path, package, dependencies) in members {
        let root = workspace_path(path, package.workspace.as_deref(), &roots);
        let mut info = ModuleDepInfo {
            deps: BTreeSet::new(),
            locations: BTreeMap::new(),
            inherited: BTreeMap::new(),
            paths: BTreeMap::new(),
        };
        for (key, value) in dependencies {
            if value.get("optional").and_then(toml::Value::as_bool) == Some(true) {
                continue;
            }
            let (spec, source) = if value.get("workspace").and_then(toml::Value::as_bool)
                == Some(true)
            {
                // An unresolved alias is not evidence of an edge to a namesake crate.
                let Some(entry) = root.and_then(|owner| roots[owner].dependencies.get(&key)) else {
                    inventory.partial = true;
                    continue;
                };
                (entry, root)
            } else {
                (&value, None)
            };
            record_dependency(&mut info, path, key, spec, source);
        }
        inventory
            .domains
            .entry(Domain::Cargo)
            .or_default()
            .insert(package.name, path, info);
    }
}

fn record_dependency(
    info: &mut ModuleDepInfo,
    path: &Utf8PathBuf,
    key: String,
    spec: &toml::Value,
    source: Option<&Utf8PathBuf>,
) {
    let name = spec
        .get("package")
        .and_then(toml::Value::as_str)
        .map_or(key, str::to_owned);
    if let Some(relative) = spec.get("path").and_then(toml::Value::as_str) {
        // Inherited paths are relative to the workspace manifest, not the member.
        let paths = info.paths.entry(name.clone()).or_default();
        if let Some(target) = relative_manifest(source.unwrap_or(path), relative) {
            *paths.entry(target).or_default() |= source.is_some();
        }
    }
    if let Some(owner) = source.filter(|p| *p != path) {
        info.inherited.insert(name.clone(), owner.clone());
    }
    info.deps.insert(name);
}

fn relative_manifest(path: &Utf8Path, relative: &str) -> Option<Utf8PathBuf> {
    let dir = path.parent()?;
    let mut owner = dir.to_owned();
    for part in Utf8Path::new(relative).components() {
        match part {
            Utf8Component::CurDir => (),
            Utf8Component::Normal(name) => owner.push(name),
            Utf8Component::ParentDir if owner.pop() => (),
            Utf8Component::Prefix(_) | Utf8Component::RootDir | Utf8Component::ParentDir => {
                return None
            }
        }
    }
    Some(owner.join("Cargo.toml"))
}

fn workspace_path<'a>(
    path: &Utf8Path,
    explicit: Option<&str>,
    roots: &BTreeMap<&'a Utf8PathBuf, Workspace>,
) -> Option<&'a Utf8PathBuf> {
    let dir = path.parent()?;
    if let Some(relative) = explicit {
        return roots
            .get_key_value(&relative_manifest(path, relative)?)
            .map(|(&p, _)| p);
    }
    dir.ancestors().find_map(|dir| {
        roots
            .get_key_value(&dir.join("Cargo.toml"))
            .map(|(&p, _)| p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_workspace_or_explicit_owner_must_be_in_snapshot() {
        let outer = Utf8PathBuf::from("Cargo.toml");
        let inner = Utf8PathBuf::from("sdk/Cargo.toml");
        let roots = [&outer, &inner]
            .map(|path| {
                (
                    path,
                    Workspace {
                        dependencies: Dependencies::new(),
                    },
                )
            })
            .into();
        let member = Utf8Path::new("sdk/game/Cargo.toml");
        assert_eq!(workspace_path(member, None, &roots), Some(&inner));
        assert_eq!(
            workspace_path(member, Some("./../.."), &roots),
            Some(&outer)
        );
        assert_eq!(
            workspace_path(member, Some("../../sdk"), &roots),
            Some(&inner)
        );
        assert_eq!(workspace_path(member, Some("../../.."), &roots), None);
        assert_eq!(workspace_path(member, Some("../absent"), &roots), None);
    }
}
