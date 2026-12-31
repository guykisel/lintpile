//! Evaluate effective file flags and already reachable dialogue states.
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    records::{inspect, Records},
    Inventory,
};

pub struct Target {
    pub version: u32,
    pub id: u8,
    pub safe: Option<bool>,
    pub desktop: bool,
    pub legacy: bool,
    pub server: bool,
}

/// `#if SAFE` / `#elif DESKTOP && LEGACY && !SERVER`, after file-local overrides.
pub fn renderer(
    version: u32,
    inventory: Inventory,
    rows: &[Target],
) -> Records<u8, &Target, &'static str> {
    inspect(
        &version,
        inventory,
        rows.iter().map(|t| (t.version, t.id, t)),
        |t| {
            if t.safe == Some(true) {
                Missing("earlier safe arm")
            } else if !t.desktop || !t.legacy || t.server {
                Missing("unsupported renderer")
            } else if t.safe.is_none() {
                Unknown
            } else {
                Covered(t)
            }
        },
    )
}

pub struct Visit {
    pub menu: u32,
    pub path: u8,
    pub gate_open: Option<bool>,
}

/// An independent response needs a closed gate. A sibling response being
/// enabled does not consume this visit. Supply state *after* any writes.
pub fn response(
    menu: u32,
    inventory: Inventory,
    visits: &[Visit],
) -> Records<u8, &Visit, &'static str> {
    inspect(
        &menu,
        inventory,
        visits.iter().map(|v| (v.menu, v.path, v)),
        |v| match v.gate_open {
            Some(false) => Covered(v),
            Some(true) => Missing("gate open"),
            None => Unknown,
        },
    )
}

#[cfg(not(test))]
fn main() {
    let targets = [Target {
        version: 1,
        id: 7,
        safe: Some(false),
        desktop: true,
        legacy: true,
        server: false,
    }];
    if let Covered(hit) = renderer(1, Inventory::Complete, &targets).active() {
        println!("Renderer selected on target {}", hit.id);
    }
    let visits = [Visit {
        menu: 1,
        path: 2,
        gate_open: Some(true),
    }];
    if let Missing(()) = response(1, Inventory::Complete, &visits).active() {
        println!("Response impossible on supplied paths");
    }
}
