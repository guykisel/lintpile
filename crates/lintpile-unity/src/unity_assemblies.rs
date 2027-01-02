//! Declared assembly identities for one supplied Unity project and target.
//! The caller establishes membership, not the files visible in a snapshot.
use crate::{
    references::AssetGuid,
    resolution::{ProviderIndex, Resolution},
    unity,
};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{LintpileConfig, Location, SnapshotFiles, WorkspaceContext};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize)]
pub struct UnityAsmdef {
    pub name: String,
    #[serde(default)]
    pub references: Vec<String>,
}

/// A single entry in an assembly definition's references array.
/// The selector is the decoded JSON string, not a normalized name or source span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssemblyReference<'a> {
    pub owner: &'a Utf8Path,
    /// Zero-based array index within this owner, including repetitions.
    pub ordinal: usize,
    pub selector: &'a str,
}

impl UnityAsmdef {
    /// Attach the path from the caller's snapshot before applying rule policy.
    pub fn occurrences<'a>(
        &'a self,
        owner: &'a Utf8Path,
    ) -> impl Iterator<Item = AssemblyReference<'a>> {
        self.references
            .iter()
            .enumerate()
            .map(move |(ordinal, selector)| AssemblyReference {
                owner,
                ordinal,
                selector,
            })
    }

    pub fn parse(text: &str) -> Option<Self> {
        parse(text)
    }
}

#[derive(Deserialize)]
struct Folder {
    reference: String,
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()
}

pub struct Assemblies {
    definitions: BTreeMap<Utf8PathBuf, UnityAsmdef>,
    folders: BTreeMap<Utf8PathBuf, Folder>,
    names: ProviderIndex<String, Utf8PathBuf>,
    ids: ProviderIndex<AssetGuid, Utf8PathBuf>,
}

impl Assemblies {
    /// Supply all active .asmdef and .asmref paths, including unreadable ones.
    /// Reject other inventory entries rather than silently dropping them.
    pub fn new(
        active: &BTreeSet<Utf8PathBuf>,
        workspace: &WorkspaceContext,
        config: &LintpileConfig,
    ) -> Option<Self> {
        let files = SnapshotFiles::new(workspace, config, Some);
        let mut providers = BTreeSet::new();
        let mut folders = BTreeMap::new();
        for path in active {
            match path.extension()? {
                "asmdef" => {
                    providers.insert(path.clone());
                }
                "asmref" => {
                    if let Ok(text) = files.text(path)
                        && let Some(folder) = parse(&text)
                    {
                        folders.insert(path.clone(), folder);
                    }
                }
                _ => return None,
            }
        }
        let mut definitions = BTreeMap::new();
        let names = ProviderIndex::for_target(&providers, |path| {
            let definition = UnityAsmdef::parse(&files.text(path).ok()?)?;
            if definition.name.trim().is_empty() {
                return None;
            }
            let entry = (definition.name.clone(), Location::file(path.clone()));
            definitions.insert(path.clone(), definition);
            Some(vec![entry])
        });
        let ids = ProviderIndex::for_target(&providers, |path| {
            definitions.get(path)?;
            Some(vec![unity::guid(
                &files,
                path.with_extension("asmdef.meta"),
                "AssemblyDefinitionImporter:",
            )?])
        });
        Some(Self {
            definitions,
            folders,
            names,
            ids,
        })
    }

    pub fn name(&self, path: &Utf8Path) -> Option<&str> {
        Some(&self.definitions.get(path)?.name)
    }

    /// Readable, named .asmdef declarations, including those without references.
    /// Compare paths with the supplied active .asmdef set for coverage gaps.
    pub fn declarations(&self) -> impl Iterator<Item = (&Utf8Path, &UnityAsmdef)> {
        self.definitions
            .iter()
            .map(|(path, definition)| (path.as_path(), definition))
    }

    /// Resolve each occurrence within this selection, in path then array order.
    /// Missing here does not establish a broken dependency outside the selection.
    pub fn references(
        &self,
    ) -> impl Iterator<Item = (AssemblyReference<'_>, Resolution<'_, Utf8PathBuf>)> {
        self.declarations().flat_map(|(path, definition)| {
            definition
                .occurrences(path)
                .map(|reference| (reference, self.resolve(reference.selector)))
        })
    }

    /// One result per `references` entry, in source order (including repeats).
    /// None means the requested manifest was not active or could not be read.
    pub fn dependencies(&self, path: &Utf8Path) -> Option<Vec<Resolution<'_, Utf8PathBuf>>> {
        Some(
            self.definitions
                .get(path)?
                .occurrences(path)
                .map(|reference| self.resolve(reference.selector))
                .collect(),
        )
    }

    /// The owner selected by this .asmref, not a dependency of the folder.
    pub fn owner(&self, path: &Utf8Path) -> Option<Resolution<'_, Utf8PathBuf>> {
        Some(self.resolve(&self.folders.get(path)?.reference))
    }

    fn resolve(&self, selector: &str) -> Resolution<'_, Utf8PathBuf> {
        if let Some(hex) = selector.strip_prefix("GUID:") {
            AssetGuid::parse(hex).map_or(Resolution::Unsupported, |id| self.ids.resolve(&id))
        } else if selector.is_empty() || selector.contains(':') || selector.trim() != selector {
            Resolution::Unsupported
        } else {
            self.names.resolve(selector)
        }
    }
}
