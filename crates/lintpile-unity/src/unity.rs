use crate::references::AssetGuid;
use camino::Utf8PathBuf;
use lintpile_core::{LineCol, Location, SnapshotFiles, SourceSlice};

pub(crate) fn guid(
    files: &SnapshotFiles<'_>,
    sidecar: Utf8PathBuf,
    importer: &str,
) -> Option<(AssetGuid, Location)> {
    let text = files.text(&sidecar).ok()?;
    declaration(&text, sidecar, importer)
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
