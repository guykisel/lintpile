//! Script membership from a trusted, complete player compilation export,
//! independent of which project files are available to this scan.
//! Only the Windows x64 player without tests, project Assets and canonical
//! version-2 script sidecars. Not an assembly evaluator or asset importer.
use crate::{references::ScriptGuid, resolution::ProviderIndex};
use camino::Utf8PathBuf;
use lintpile_core::{LineCol, LintpileConfig, Location, SourceSlice, WorkspaceContext};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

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
        let mut files = BTreeMap::new();
        for file in &workspace.files {
            files
                .entry(&file.rel_path)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(file));
        }
        ProviderIndex::for_target(&self.active, |script| {
            let source = files.get(script).copied().flatten()?;
            if source.metadata.is_symlink {
                return None;
            }
            let sidecar = script.with_extension("cs.meta");
            let meta = files.get(&sidecar).copied().flatten()?;
            let text = workspace.read_text(meta, config)?;
            let (guid, location) = declaration(&text, sidecar)?;
            Some(vec![(guid, location)])
        })
    }
}

fn declaration(text: &str, sidecar: Utf8PathBuf) -> Option<(ScriptGuid, Location)> {
    let mut lines = SourceSlice::new(text).lines();
    let header = lines.next()?.text();
    if header.strip_prefix('\u{feff}').unwrap_or(header) != "fileFormatVersion: 2" {
        return None;
    }
    let line = lines.next()?;
    let prefix = "guid: ";
    let guid = ScriptGuid::parse(line.text().strip_prefix(prefix)?)?;
    // Unity can omit the entire importer block when it has no settings.
    if lines
        .next()
        .is_some_and(|line| line.text() != "MonoImporter:")
        || lines.any(|line| !line.text().is_empty() && !line.text().starts_with(' '))
    {
        return None;
    }
    let span = line.get(prefix.len()..line.text().len())?.span();
    let location = Location::file(sidecar).with_span(
        span,
        Some(LineCol {
            line: 2,
            column: prefix.len() + 1,
        }),
    );
    Some((guid, location))
}
