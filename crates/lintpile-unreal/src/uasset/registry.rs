//! Compare a loose `/Game/` inventory with a matching editor registry export.
//! Count distinct source-target pairs, never occurrences or an inferred cook.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{parse_uasset_header, HeaderParseError, PackageLayout, Ue4, Ue5};

pub mod calibration;

const EDITOR_QUERY_SETS_VERSION: u32 = 1;

type Names = BTreeSet<String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    version: u32,
    engine: String,
    revision: String,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    package: String,
    queries: Option<Queries>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Queries {
    all: Names,
    hard: Names,
    soft: Names,
    hard_game: Names,
    hard_editor: Names,
    soft_game: Names,
    soft_editor: Names,
}

// Saved package identities can contain `+`, even though it separates
// entries in a cook command. Never treat a registry name as an argument.
pub(super) fn saved_package(name: &str) -> bool {
    package_parts(name).is_some()
}

fn package_parts(name: &str) -> Option<(&str, &str)> {
    let (mount, path) = name.strip_prefix('/')?.split_once('/')?;
    std::iter::once(mount)
        .chain(path.split('/'))
        .all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
        })
        .then_some((mount, path))
}

fn game(name: &str) -> bool {
    name.starts_with("/Game/") && saved_package(name)
}

impl Queries {
    fn validate(&self, source: &str) -> Result<(), String> {
        if self.all.iter().any(|name| !game(name) || name == source) {
            return Err(format!("expected distinct /Game/ targets for {source}"));
        }
        self.validate_unions(source)
    }

    fn validate_unions(&self, source: &str) -> Result<(), String> {
        if !self.all.iter().eq(self.hard.union(&self.soft))
            || !self.hard.iter().eq(self.hard_game.union(&self.hard_editor))
            || !self.soft.iter().eq(self.soft_game.union(&self.soft_editor))
        {
            return Err(format!("inconsistent registry queries for {source}"));
        }
        Ok(())
    }
}

/// Keep only the selected package names, not the full name table.
pub struct Header(Result<Names, HeaderGap>);

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeaderGap {
    Missing,
    Incomplete,
    Unsupported,
    Invalid,
}

impl From<HeaderParseError> for HeaderGap {
    fn from(error: HeaderParseError) -> Self {
        use HeaderParseError::{
            InvalidCount, InvalidMagic, TooShort, Truncated, UnsupportedLegacyVersion,
        };
        match error {
            TooShort | Truncated(_) => Self::Incomplete,
            UnsupportedLegacyVersion(_) => Self::Unsupported,
            InvalidMagic(_) | InvalidCount(_) => Self::Invalid,
        }
    }
}

impl Header {
    /// Select only the saved soft package table, independent of import rows.
    pub fn from_soft_prefix(bytes: &[u8]) -> Self {
        Self(super::soft_package_references(bytes))
    }

    pub fn from_prefix(bytes: &[u8]) -> Self {
        Self(match parse_uasset_header(bytes) {
            Ok(header)
                if PackageLayout::new(
                    Ue4(header.file_version_ue4),
                    Ue5(header.file_version_ue5),
                )
                .import_stride()
                .is_none() =>
            {
                Err(HeaderGap::Unsupported)
            }
            Ok(header)
                if header.import_table_complete && header.names.len() == header.name_count =>
            {
                Ok(header.imported_packages)
            }
            Ok(_) => Err(HeaderGap::Incomplete),
            Err(error) => Err(error.into()),
        })
    }
}

/// Exact precision is `confirmed / candidates`, undefined for zero candidates.
#[derive(Default, Serialize)]
pub struct Score {
    pub candidates: usize,
    pub confirmed: usize,
    pub confirmed_hard: usize,
    pub confirmed_soft: usize,
    pub missed: usize,
}

#[derive(Serialize)]
pub struct Matches {
    pub hard: Names,
    pub soft: Names,
    pub unconfirmed: Names,
    pub missed_hard: Names,
    pub missed_soft: Names,
}

#[derive(Serialize)]
pub struct Comparison {
    pub engine: String,
    pub revision: String,
    pub score: Score,
    pub compared: BTreeMap<String, Matches>,
    pub header_gaps: BTreeMap<String, HeaderGap>,
    pub registry_gaps: Names,
}

/// `engine` and `revision` are independent pins for the supplied headers.
/// A missing row or unavailable query is not a successful empty result.
pub fn compare(
    engine: &str,
    revision: &str,
    headers: BTreeMap<String, Header>,
    json: &[u8],
) -> Result<Comparison, String> {
    let mut sources = validated_sources(engine, revision, json)?;
    let mut result = Comparison {
        engine: engine.to_owned(),
        revision: revision.to_owned(),
        score: Score::default(),
        compared: BTreeMap::new(),
        header_gaps: BTreeMap::new(),
        registry_gaps: Names::new(),
    };
    for (name, Header(header)) in headers {
        if !game(&name) {
            return Err(format!("invalid /Game/ header identity: {name:?}"));
        }
        let queries = sources.remove(&name).flatten();
        if queries.is_none() {
            result.registry_gaps.insert(name.clone());
        }
        let mut candidates = match header {
            Ok(names) => names,
            Err(reason) => {
                result.header_gaps.insert(name, reason);
                continue;
            }
        };
        let Some(q) = queries else { continue };
        candidates.retain(|target| target.starts_with("/Game/") && target != &name);
        result.score.candidates += candidates.len();
        result.score.confirmed += candidates.intersection(&q.all).count();
        result.score.missed += q.all.difference(&candidates).count();
        let matches = Matches {
            hard: &candidates & &q.hard,
            soft: &candidates & &q.soft,
            unconfirmed: &candidates - &q.all,
            missed_hard: &q.hard - &candidates,
            missed_soft: &q.soft - &candidates,
        };
        result.score.confirmed_hard += matches.hard.len();
        result.score.confirmed_soft += matches.soft.len();
        result.compared.insert(name, matches);
    }
    for (name, queries) in sources {
        if queries.is_none() {
            result.registry_gaps.insert(name.clone());
        }
        result.header_gaps.insert(name, HeaderGap::Missing);
    }
    Ok(result)
}

pub(crate) fn hard_game(
    engine: &str,
    revision: &str,
    json: &[u8],
) -> Result<BTreeMap<String, Option<Names>>, String> {
    Ok(validated_sources(engine, revision, json)?
        .into_iter()
        .map(|(name, q)| (name, q.map(|q| q.hard_game)))
        .collect())
}

fn validated_sources(
    engine: &str,
    revision: &str,
    json: &[u8],
) -> Result<BTreeMap<String, Option<Queries>>, String> {
    let export: Export = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if export.version != EDITOR_QUERY_SETS_VERSION
        || export.engine != engine
        || export.revision != revision
        || [engine, revision].iter().any(|s| s.trim().is_empty())
    {
        return Err("expected editor registry version 1 and matching engine and revision".into());
    }
    let mut sources = BTreeMap::new();
    for Source { package, queries } in export.sources {
        if !game(&package) {
            return Err(format!("invalid /Game/ source: {package:?}"));
        }
        if let Some(q) = &queries {
            q.validate(&package)?;
        }
        if sources.insert(package, queries).is_some() {
            return Err("duplicate registry source".into());
        }
    }
    Ok(sources)
}
