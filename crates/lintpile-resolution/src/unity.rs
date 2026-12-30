use crate::references::AssetGuid;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    LineCol, LintpileConfig, Location, SourceSlice, WorkspaceContext, WorkspaceFileSummary,
};
use std::collections::BTreeMap;

pub(crate) struct Snapshot<'a> {
    workspace: &'a WorkspaceContext,
    config: &'a LintpileConfig,
    files: BTreeMap<&'a Utf8Path, Option<&'a WorkspaceFileSummary>>,
}

impl<'a> Snapshot<'a> {
    pub(crate) fn new(workspace: &'a WorkspaceContext, config: &'a LintpileConfig) -> Self {
        let mut files = BTreeMap::new();
        for file in &workspace.files {
            files
                .entry(file.rel_path.as_path())
                .and_modify(|slot| *slot = None)
                .or_insert(Some(file));
        }
        Self {
            workspace,
            config,
            files,
        }
    }

    pub(crate) fn file(&self, path: &Utf8Path) -> Option<&WorkspaceFileSummary> {
        self.files
            .get(path)
            .copied()
            .flatten()
            .filter(|file| !file.metadata.is_symlink)
    }

    pub(crate) fn text(&self, path: &Utf8Path) -> Option<String> {
        self.workspace.read_text(self.file(path)?, self.config)
    }

    pub(crate) fn guid(
        &self,
        sidecar: Utf8PathBuf,
        importer: &str,
    ) -> Option<(AssetGuid, Location)> {
        let text = self.text(&sidecar)?;
        declaration(&text, sidecar, importer)
    }
}

fn declaration(text: &str, sidecar: Utf8PathBuf, importer: &str) -> Option<(AssetGuid, Location)> {
    let mut lines = SourceSlice::new(text).lines();
    let header = lines.next()?.text();
    if header.strip_prefix('\u{feff}').unwrap_or(header) != "fileFormatVersion: 2" {
        return None;
    }
    let line = lines.next()?;
    let prefix = "guid: ";
    let guid = AssetGuid::parse(line.text().strip_prefix(prefix)?)?;
    // Unity can omit the entire importer block when it has no settings.
    if lines.next().is_some_and(|line| line.text() != importer)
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
