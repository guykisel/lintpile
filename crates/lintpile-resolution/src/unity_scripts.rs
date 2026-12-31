//! Script membership from a trusted, complete player compilation export,
//! independent of which project files are available to this scan.
//! Only the Windows x64 player without tests, project Assets and canonical
//! version-2 script sidecars. Not an assembly evaluator or asset importer.
use crate::{references::ScriptGuid, resolution::ProviderIndex, unity};
use camino::Utf8PathBuf;
use lintpile_core::{LintpileConfig, SnapshotFiles, WorkspaceContext};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Export {
    target: String,
    selection: String,
    complete: bool,
    source_files: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MembershipError {
    MalformedExport,
    UnsupportedTarget,
    PartialExport,
    Package,
    UnsupportedPath,
    DuplicateSource,
}

/// Rebuild from the matching compilation export on any target or source
/// membership change. Completeness is an explicit assertion by the producer.
#[derive(Debug)]
pub struct PlayerScripts {
    active: BTreeSet<Utf8PathBuf>,
}

impl PlayerScripts {
    /// Parse a flat source list exported from Unity, never a directory listing.
    /// Require canonical project-relative paths and reject the whole export on
    /// unsupported members: dropping a provider could manufacture uniqueness.
    pub fn from_export(json: &str) -> Result<Self, MembershipError> {
        use MembershipError::{
            DuplicateSource, MalformedExport, Package, PartialExport, UnsupportedPath,
            UnsupportedTarget,
        };
        let export = serde_json::from_str::<Export>(json.strip_prefix('\u{feff}').unwrap_or(json))
            .map_err(|_| MalformedExport)?;
        if export.target != "StandaloneWindows64"
            || export.selection != "PlayerWithoutTestAssemblies"
        {
            return Err(UnsupportedTarget);
        }
        if !export.complete {
            return Err(PartialExport);
        }
        let mut active = BTreeSet::new();
        for path in export.source_files {
            if path.starts_with("Packages/") {
                return Err(Package);
            }
            if !path.starts_with("Assets/")
                || camino::Utf8Path::new(&path).extension() != Some("cs")
                || path.contains(['\\', ':', '\0'])
                || path.split('/').any(|part| {
                    part.is_empty() || part.starts_with('.') || part.ends_with(['~', ' ', '.'])
                })
            {
                return Err(UnsupportedPath);
            }
            if !active.insert(Utf8PathBuf::from(path)) {
                return Err(DuplicateSource);
            }
        }
        Ok(Self { active })
    }

    pub fn active(&self) -> &BTreeSet<Utf8PathBuf> {
        &self.active
    }

    /// Index once per snapshot, even for a query about a single use. The script
    /// is a membership witness; the GUID is declared by its sidecar. Missing
    /// files, duplicate summaries and unsupported metadata stay unexamined.
    pub fn index(
        &self,
        workspace: &WorkspaceContext,
        config: &LintpileConfig,
    ) -> ProviderIndex<ScriptGuid, Utf8PathBuf> {
        let files = SnapshotFiles::new(workspace, config, Some);
        ProviderIndex::for_target(&self.active, |script| {
            files.file(script).ok()?;
            let sidecar = script.with_extension("cs.meta");
            let (guid, location) = unity::guid(&files, sidecar, "MonoImporter:")?;
            Some(vec![(guid, location)])
        })
    }
}
