//! Positive evidence of numerical data, independent of file decoding.
use camino::{Utf8Path, Utf8PathBuf};
use serde::Deserialize;
use std::collections::BTreeSet;

/// URI segments only become comparison keys. Never dereference a URI or
/// pass its decoded path to the filesystem.
fn local_path(model: &Utf8Path, uri: &str) -> Option<Utf8PathBuf> {
    // Avoid parsing the potentially large payload of an embedded data URI.
    if uri
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
    {
        return None;
    }
    let reference = uriparse::URIReference::try_from(uri).ok()?;
    if reference.scheme().is_some()
        || reference.authority().is_some()
        || reference.path().is_absolute()
    {
        return None;
    }
    let mut path = model.parent()?.to_owned();
    for segment in reference.path().segments() {
        let name = percent_encoding::percent_decode_str(segment.as_str())
            .decode_utf8()
            .ok()?;
        match name.as_ref() {
            "." => (),
            ".." => {
                if !path.pop() {
                    return None;
                }
            }
            "" => return None,
            part if part.contains(['/', '\\', ':', '\0']) => return None,
            part => path.push(part),
        }
    }
    Some(path)
}

#[derive(Deserialize)]
struct Model {
    asset: Asset,
    buffers: Vec<Buffer>,
}

#[derive(Deserialize)]
struct Asset {
    version: String,
}

#[derive(Deserialize)]
struct Buffer {
    uri: Option<String>,
    #[serde(rename = "byteLength")]
    length: u64,
}

/// Paths with evidence that raw bytes carry values. A missing entry is not
/// permission to edit: decoding, syntax and rule policy are separate checks.
#[derive(Default)]
pub struct ByteRoles(BTreeSet<Utf8PathBuf>);

impl ByteRoles {
    pub fn is_model(path: &Utf8Path) -> bool {
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("gltf"))
    }

    /// Consume one complete selected file. The declaration, not an extension
    /// or matching byte count, makes normalization unsafe. A damaged buffer
    /// still needs preserving. No information about a referenced file is read.
    pub fn from_file(path: &Utf8Path, bytes: &[u8]) -> Option<Self> {
        if lintpile_formats::RawPixmap::probe(bytes, None).is_ok() {
            return Some(Self(BTreeSet::from([path.to_owned()])));
        }
        if !Self::is_model(path) {
            return None;
        }
        let model: Model = serde_json::from_slice(bytes).ok()?;
        if model.asset.version != "2.0" {
            return None;
        }
        Some(Self(
            model
                .buffers
                .into_iter()
                .filter(|b| b.length > 0)
                .filter_map(|b| local_path(path, b.uri.as_deref()?))
                .collect(),
        ))
    }

    pub fn merge(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub fn requires_byte_preservation(&self, path: &Utf8Path) -> bool {
        self.0.contains(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_segments_once_without_remote_or_escaping_paths() {
        let model = Utf8Path::new("mesh/hero.gltf");
        for (uri, relative) in [
            ("colors.bin", "mesh/colors.bin"),
            ("./%63olors.bin", "mesh/colors.bin"),
            ("../A%20B+c", "A B+c"),
            ("%2563olors", "mesh/%63olors"),
            ("%C3%A9", "mesh/é"),
        ] {
            assert_eq!(
                local_path(model, uri).as_deref(),
                Some(Utf8Path::new(relative))
            );
        }
        for uri in [
            "",
            "//elsewhere/file",
            "../../outside",
            "/absolute",
            "a%2Fb",
            "a%5cb",
            "a%00b",
            "c:/drive",
            "broken%a",
            "%FE",
            "data:,hello",
            "https://example.invalid/a",
        ] {
            assert_eq!(local_path(model, uri), None, "{uri}");
        }
    }
}
