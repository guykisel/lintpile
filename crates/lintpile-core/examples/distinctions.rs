//! Synthetic deterministic contracts, not a game loader or cache.
use lintpile_core::{
    distinctions::{agreement, analyze, Difference, Effect, Report, Transition},
    Inventory::Complete,
    Location,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Vault {
    pub bits: [bool; 3],
    pub inside: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Command {
    ToggleA,
    ToggleB,
    Tint,
    Enter,
    Use,
    Inspect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    A,
    B,
    Tint,
    Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Original,
    Inspection,
}

fn rows() -> impl Iterator<Item = [bool; 3]> {
    (0..8).map(|n| [n & 4 != 0, n & 2 != 0, n & 1 != 0])
}

pub fn vault_step(
    mut state: Vault,
    input: Command,
    version: Version,
) -> Transition<Vault, bool, Location> {
    let mut output = false;
    let site = match input {
        Command::ToggleA => {
            state.bits[0] ^= true;
            "toggle_a"
        }
        Command::ToggleB => {
            state.bits[1] ^= true;
            "toggle_b"
        }
        Command::Tint => {
            state.bits[2] ^= true;
            "toggle_tint"
        }
        Command::Enter => {
            state.inside = true;
            "enter"
        }
        Command::Use => {
            output = state.inside && (state.bits[0] ^ state.bits[1]);
            "use"
        }
        Command::Inspect => {
            output = version == Version::Inspection && state.inside && state.bits[0];
            "inspect"
        }
    };
    Transition::Emit(Effect {
        next: state,
        output,
        site: Location::file(site),
    })
}

pub type Saves = Report<Vault, Field, Difference<Vault, Command, bool, Location>>;

pub fn vault(version: Version) -> Option<Saves> {
    let alphabet = BTreeSet::from([
        Command::ToggleA,
        Command::ToggleB,
        Command::Tint,
        Command::Enter,
        Command::Use,
        Command::Inspect,
    ]);
    let checkpoints = rows()
        .map(|bits| Vault {
            bits,
            inside: false,
        })
        .collect();
    analyze(
        &checkpoints,
        Complete,
        &[Field::A, Field::B, Field::Tint, Field::Phase].into(),
        |state, field| match field {
            Field::A => state.bits[0],
            Field::B => state.bits[1],
            Field::Tint => state.bits[2],
            Field::Phase => state.bits[0] ^ state.bits[1],
        },
        |pair| agreement(pair, &alphabet, Complete, |s, i| vault_step(s, i, version)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edit {
    ToggleX,
    ToggleY,
    Switch,
    Query,
}

pub type Catalogs = Report<[bool; 3], usize, Difference<[bool; 3], Edit, bool, Location>>;

/// X and Y membership, then the selected catalog. With no edits only
/// the currently selected membership is observable.
pub fn catalogs(alphabet: &BTreeSet<Edit>) -> Option<Catalogs> {
    analyze(
        &rows().collect(),
        Complete,
        &[0, 1, 2].into(),
        |row: [bool; 3], field| row[field],
        |pair| {
            agreement(pair, alphabet, Complete, |mut row, input| {
                let mut output = false;
                let site = match input {
                    Edit::ToggleX => {
                        row[0] ^= true;
                        "catalog_x"
                    }
                    Edit::ToggleY => {
                        row[1] ^= true;
                        "catalog_y"
                    }
                    Edit::Switch => {
                        row[2] ^= true;
                        "selector"
                    }
                    Edit::Query => {
                        output = row[usize::from(row[2])];
                        "query"
                    }
                };
                Transition::Emit(Effect {
                    next: row,
                    output,
                    site: Location::file(site),
                })
            })
        },
    )
}

pub fn main() {
    for v in [Version::Original, Version::Inspection] {
        if let Some(result) = vault(v) {
            println!(
                "{v:?}: {} conflicts, {:?}",
                result.conflicts.len(),
                result.alternatives
            );
        }
    }
    for inputs in [
        [Edit::Query].into(),
        [Edit::ToggleX, Edit::ToggleY, Edit::Switch, Edit::Query].into(),
    ] {
        if let Some(result) = catalogs(&inputs) {
            println!(
                "{inputs:?}: {} conflicts, {:?}",
                result.conflicts.len(),
                result.alternatives
            );
        }
    }
}
