//! Two policies on supplied contracts, not a recognizer for API spellings.
use lintpile_core::{
    writeback::{
        observe,
        Access::{Borrow, ContainerCopy, Copy, Dereference},
        Observation,
        Step::{Bind, Insert, Root, Transfer, Write},
        TransferMode::{self, Replace, Union},
        Unknown,
        Value::{Link, Plain, Set},
    },
    Inventory::Complete,
};

// Replacing an entry is different from editing the item selected by it.
fn lost_slot(read: &Observation<'_, &str, &str>) -> bool {
    read.events
        .iter()
        .any(|e| matches!(e.step, Write(_, Link(_))) && !e.contributes)
}

// Every new label, including independent edits to the original, is required.
fn dropped_labels(read: &Observation<'_, &str, u32>) -> Vec<u32> {
    read.events
        .iter()
        .filter(|e| matches!(e.step, Insert(_)) && !e.contributes)
        .map(|e| *e.site)
        .collect()
}

fn inventory() -> Result<(), Unknown> {
    let mut path = vec![
        (Root("old.hp", Plain), "original item"),
        (Root("new.hp", Plain), "replacement item"),
        (Root("slot", Link("old.hp")), "inventory[0]"),
        (
            Bind {
                from: "slot",
                into: "copy",
                access: ContainerCopy,
            },
            "get array",
        ),
        (
            Bind {
                from: "copy",
                into: "hp",
                access: Dereference,
            },
            "copy[0].hp",
        ),
        (Write("hp", Plain), "damage item"),
        (Write("copy", Link("new.hp")), "replace slot"),
    ];
    assert!(lost_slot(&observe(&path, "slot", Complete, 8)?));
    let item = observe(&path, "old.hp", Complete, 8)?;
    assert!(item
        .events
        .iter()
        .any(|e| *e.site == "damage item" && e.contributes));
    path.push((
        Transfer {
            from: "copy",
            to: "slot",
            mode: Replace,
        },
        "set array",
    ));
    assert!(!lost_slot(&observe(&path, "slot", Complete, 8)?));
    Ok(())
}

fn manifest(mode: TransferMode) -> Result<Vec<u32>, Unknown> {
    // A helper borrows the snapshot. Publish it after a separate owner edit.
    let path = [
        (Root("owner", Set), 10),
        (
            Bind {
                from: "owner",
                into: "snapshot",
                access: Copy,
            },
            11,
        ),
        (Insert("owner"), 20),
        (
            Bind {
                from: "snapshot",
                into: "batch",
                access: Borrow,
            },
            21,
        ),
        (Insert("batch"), 30),
        (
            Transfer {
                from: "snapshot",
                to: "owner",
                mode,
            },
            31,
        ),
    ];
    Ok(dropped_labels(&observe(&path, "owner", Complete, 6)?))
}

fn main() -> Result<(), Unknown> {
    inventory()?;
    assert_eq!(manifest(Replace)?, [20]);
    assert_eq!(manifest(Union)?, Vec::<u32>::new());
    Ok(())
}
