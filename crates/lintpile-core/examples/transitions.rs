//! Tiny declared products. All forward jumps are legal and atomically
//! visible here. Neither adapter performs I/O or invokes another rule.
use lintpile_core::{
    coverage::Coverage, graph::transitions::Model, Inventory, Location, SourceSlice,
};
use std::collections::BTreeMap;

fn forward<const N: usize, E>(states: BTreeMap<[u8; N], Coverage<(), E>>) -> Model<u8, E, N> {
    let mut moves = BTreeMap::new();
    for &from in states.keys() {
        for &to in states.keys() {
            if from != to && from.iter().zip(to).all(|(&old, new)| old <= new) {
                moves.insert((from, to), Location::file("atomic-forward.toml"));
            }
        }
    }
    Model {
        states,
        moves,
        inventory: Inventory::Complete,
    }
}

/// The four declared files for a pack: old, dual with old request,
/// dual with new request, new. Unique plain ASCII keys in this fixture.
pub fn catalog(pack: usize, version: u8) -> String {
    let suffixes: &[u8] = match version {
        0 => &[0],
        3 => &[1],
        _ => &[0, 1],
    };
    let exports = suffixes
        .iter()
        .map(|s| serde_json::json!({"id":format!("item_{pack}_{s}")}))
        .collect::<Vec<_>>();
    serde_json::json!({"exports":exports,"want":format!("item_{}_{}",(pack+1)%3,u8::from(version>=2))}).to_string()
}

fn compatible(versions: [u8; 3]) -> Option<Coverage<(), Location>> {
    let files = [0, 1, 2].map(|i| catalog(i, versions[i]));
    let parsed = files
        .iter()
        .map(|text| serde_json::from_str::<serde_json::Value>(text))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    for i in 0..3 {
        let wanted = parsed[i]["want"].as_str()?;
        if !parsed[(i + 1) % 3]["exports"]
            .as_array()?
            .iter()
            .any(|item| item["id"] == wanted)
        {
            let span = SourceSlice::new(&files[i]).find(wanted)?.span();
            return Some(Coverage::Missing(
                Location::file(format!("{i}.json")).with_span(span, None),
            ));
        }
    }
    Some(Coverage::Covered(()))
}

pub fn packs(versions: [&[u8]; 3]) -> Model<u8, Location, 3> {
    let mut states = BTreeMap::new();
    for &a in versions[0] {
        for &b in versions[1] {
            for &c in versions[2] {
                let state = [a, b, c];
                states.insert(state, compatible(state).unwrap_or(Coverage::Unknown));
            }
        }
    }
    forward(states)
}

/// Producer versions 0 and 2 publish only the corresponding format.
/// Version 1 publishes both. A pinned reader remains active throughout.
pub fn artifacts(producers: &[u8], pinned: Option<&Location>) -> Model<u8, Location, 2> {
    let mut states = BTreeMap::new();
    for &producer in producers {
        for reader in [0, 2] {
            let result = match (producer, reader, pinned) {
                (2, _, Some(site)) => Coverage::Missing(site.clone()),
                (1, _, _) => Coverage::Covered(()),
                _ if producer == reader => Coverage::Covered(()),
                _ => Coverage::Missing(Location::file("current-reader.toml")),
            };
            states.insert([producer, reader], result);
        }
    }
    forward(states)
}

pub fn main() {
    for versions in [&[0, 3][..], &[0, 1, 2, 3]] {
        let model = packs([versions; 3]);
        if let Coverage::Covered(route) = model.minimum([0; 3], [3; 3]) {
            println!("width {}: {:?}", route.width, route.states);
        }
    }
    let model = artifacts(&[0, 1, 2], Some(&Location::file("pinned-reader.toml")));
    if let Coverage::Missing(frontier) = model.minimum([0, 0], [2, 2]) {
        println!("unreachable: {:?}", frontier.blocked);
    }
}
