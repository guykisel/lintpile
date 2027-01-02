//! Compare registered World observations, not saved tables or cooked dependencies.
use super::{saved_package, Names, Queries};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

const WORLD_RESCAN_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    version: u32,
    discovery: Snapshot,
    rescan: Snapshot,
    repeat: Snapshot,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    World,
    Other,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    engine: String,
    revision: String,
    #[serde(deserialize_with = "packages")]
    on_disk: BTreeMap<String, Kind>,
    #[serde(deserialize_with = "packages")]
    queries: BTreeMap<String, Option<Queries>>,
}

fn packages<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    lintpile_core::json::unique_map(input, "registered package map", "duplicate package")
}

impl Snapshot {
    fn check(&self, engine: &str, revision: &str) -> Result<(), String> {
        if self.engine != engine || self.revision != revision {
            return Err("engine or content revision differs".into());
        }
        if !self.on_disk.keys().all(|name| saved_package(name)) {
            return Err("invalid on-disk package identity".into());
        }
        let worlds = self
            .on_disk
            .iter()
            .filter_map(|(name, kind)| (*kind == Kind::World).then_some(name));
        if self.queries.is_empty() || !self.queries.keys().eq(worlds) {
            return Err("expected one query row per registered World".into());
        }
        for (source, row) in &self.queries {
            if let Some(q) = row {
                q.validate_unions(source)?;
                if q.all
                    .iter()
                    .any(|t| t == source || !self.on_disk.contains_key(t))
                {
                    return Err(format!("self or unobserved target for {source}"));
                }
            }
        }
        Ok(())
    }
}

/// A path label for an observed change, never an ownership assertion.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    ExternalActorPath,
    ExternalObjectPath,
    Other,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum Transition {
    Unavailable,
    Stable,
    Changed { targets: BTreeMap<String, Target> },
}

fn transition(
    (mount, path): (&str, &str),
    left: Option<&Queries>,
    right: Option<&Queries>,
) -> Transition {
    let (Some(a), Some(b)) = (left, right) else {
        return Transition::Unavailable;
    };
    // The four leaf sets determine all seven sets after union validation.
    let changed: Names = [
        (&a.hard_game, &b.hard_game),
        (&a.hard_editor, &b.hard_editor),
        (&a.soft_game, &b.soft_game),
        (&a.soft_editor, &b.soft_editor),
    ]
    .into_iter()
    .flat_map(|(a, b)| a.symmetric_difference(b))
    .cloned()
    .collect();
    if changed.is_empty() {
        return Transition::Stable;
    }
    let actors = format!("/{mount}/__ExternalActors__/{path}/");
    let objects = format!("/{mount}/__ExternalObjects__/{path}/");
    let targets = changed
        .into_iter()
        .map(|name| {
            let label = if name.starts_with(&actors) {
                Target::ExternalActorPath
            } else if name.starts_with(&objects) {
                Target::ExternalObjectPath
            } else {
                Target::Other
            };
            (name, label)
        })
        .collect();
    Transition::Changed { targets }
}

#[derive(Serialize)]
pub struct World {
    pub discovery_to_rescan: Transition,
    pub rescan_to_repeat: Transition,
    discovery: Option<Queries>,
    rescan: Option<Queries>,
    repeat: Option<Queries>,
}

#[derive(Serialize)]
pub struct Report {
    engine: String,
    revision: String,
    pub worlds: BTreeMap<String, World>,
}

impl Report {
    /// Agreement on the supplied observations, not proof of complete discovery.
    pub fn stable(&self) -> bool {
        self.worlds.values().all(|w| {
            w.discovery_to_rescan == Transition::Stable && w.rescan_to_repeat == Transition::Stable
        })
    }
}

/// Compare independent captures over exactly the same on-disk package identities.
/// The caller supplies expected pins, never paths derived from the export.
pub fn compare(engine: &str, revision: &str, json: &[u8]) -> Result<Report, String> {
    let Capture {
        version,
        discovery,
        mut rescan,
        mut repeat,
    } = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if version != WORLD_RESCAN_VERSION || engine.trim().is_empty() || revision.trim().is_empty() {
        return Err("expected World calibration v1 and nonempty pins".into());
    }
    for snapshot in [&discovery, &rescan, &repeat] {
        snapshot.check(engine, revision)?;
        if snapshot.on_disk != discovery.on_disk {
            return Err("on-disk package scope differs".into());
        }
    }
    let mut worlds = BTreeMap::new();
    for (name, discovery) in discovery.queries {
        let source = super::package_parts(&name).ok_or("invalid World name")?;
        let rescan = rescan.queries.remove(&name).ok_or("missing rescan row")?;
        let repeat = repeat.queries.remove(&name).ok_or("missing repeat row")?;
        let row = World {
            discovery_to_rescan: transition(source, discovery.as_ref(), rescan.as_ref()),
            rescan_to_repeat: transition(source, rescan.as_ref(), repeat.as_ref()),
            discovery,
            rescan,
            repeat,
        };
        worlds.insert(name, row);
    }
    Ok(Report {
        engine: engine.into(),
        revision: revision.into(),
        worlds,
    })
}
