//! Two bounded projections. The caller supplies resolved group names and
//! legal spawn hexes for one scenario. No engine files are executed.
use std::collections::BTreeSet;

use lintpile_core::{Inventory, Location, SourceSlice};
use lintpile_resolution::assignment::{assign, Fit, Outcome, Pool};

/// One occupied position per line. The offset distinguishes equal names.
pub type Position<'a> = (usize, &'a str);

pub fn positions<'a>(file: &str, text: &'a str) -> Pool<Position<'a>> {
    let members = SourceSlice::new(text)
        .lines()
        .filter(|line| !line.text().is_empty())
        .map(|line| {
            (
                (line.span().start, line.text()),
                Location::file(file).with_span(line.span(), None),
            )
        })
        .collect();
    Pool {
        members,
        inventory: Inventory::Complete,
    }
}

/// Remaining group-only rows of a shapeless recipe, after exact ingredients
/// have been removed. Each line lists a nonempty set of space-separated
/// group names. The occupied input positions must be exhausted too.
pub fn craft<'a>(
    recipe: &'a Pool<Position<'a>>,
    grid: &'a Pool<Position<'a>>,
) -> Option<Outcome<'a, Position<'a>, Position<'a>, ()>> {
    if recipe.inventory != Inventory::Complete
        || grid.inventory != Inventory::Complete
        || recipe.members.len() != grid.members.len()
        || recipe
            .members
            .keys()
            .any(|(_, groups)| groups.trim().is_empty())
    {
        return None;
    }
    Some(assign(recipe, grid, |(_, required), (_, present)| {
        required
            .split_whitespace()
            .all(|group| present.split_whitespace().any(|tag| tag == group))
            .then_some(Fit::Confirmed(()))
    }))
}

pub type Hex = (i16, i16);

/// All units arrive simultaneously. Each free map hex holds one unit.
/// Missing placement policy is different from a verified empty zone.
pub fn wave<'a>(
    units: &'a Pool<Position<'a>>,
    free: &'a Pool<Hex>,
    zones: &std::collections::BTreeMap<&str, BTreeSet<Hex>>,
) -> Outcome<'a, Position<'a>, Hex, &'a str> {
    assign(units, free, |&(_, kind), hex| match zones.get(kind) {
        None => Some(Fit::Possible(kind)),
        Some(zone) => zone.contains(hex).then_some(Fit::Confirmed(kind)),
    })
}

#[cfg(not(test))]
fn main() {
    let recipe = positions("recipe", "wood\nwood red");
    let grid = positions("grid", "wood red\nwood");
    println!("Craft: {:?}", craft(&recipe, &grid));
    let units = positions("wave", "scout\nscout");
    let free = Pool {
        members: [
            ((1, 2), Location::file("river")),
            ((2, 2), Location::file("road")),
        ]
        .into(),
        inventory: Inventory::Complete,
    };
    let zones = [("scout", [(2, 2)].into())].into();
    println!("Wave: {:?}", wave(&units, &free, &zones));
}
