//! Follow one projected storage path through copies, shared referents and
//! explicit writebacks. Inputs are resolved facts on one execution path,
//! not guesses from method names, value types or non-const access.

use crate::{values::Values, Inventory};

/// One projection at a time, e.g. the slot or its referenced item's health.
/// A link names a live binding, not a recursively owned value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<K> {
    Plain,
    Link(K),
    /// Contributions combined by set union only. Not a sequence or a map.
    Set,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Borrow,
    /// Capture the current referent, even if the slot gets replaced later.
    Dereference,
    Copy,
    DefensiveCopy,
    ContainerCopy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferMode {
    Replace,
    Union,
}

/// Use fresh keys for all introductions, including shadowed names. A copy
/// duplicates this projected slot, not the object a stored link selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<K> {
    Root(K, Value<K>),
    Bind {
        from: K,
        into: K,
        access: Access,
    },
    /// Independent replacement. Changing the link does not change its target.
    Write(K, Value<K>),
    /// One independently distinguishable contribution to an additive set.
    Insert(K),
    Transfer {
        from: K,
        to: K,
        mode: TransferMode,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    Partial,
    Limit,
    /// Missing or reused binding, or a read of a missing destination.
    Binding,
    /// Invalid dereference, transfer or change of slot kind.
    Shape,
}

pub struct Event<'a, K, P> {
    pub step: Step<K>,
    pub site: &'a P,
    /// Canonical storage selected here. For a borrow or dereference this
    /// records the binding's destination, not a write to it.
    pub storage: K,
    /// On the content ancestry of this read, not necessarily indispensable
    /// (e.g. a redundant union). Borrowing or following a link selects
    /// storage, not content; check the slot separately for link replacement.
    pub contributes: bool,
}

pub struct Observation<'a, K, P> {
    pub storage: K,
    /// One per input in order, including overwritten and private effects.
    pub events: Vec<Event<'a, K, P>>,
}

#[derive(Clone, Copy)]
struct Cell<K> {
    storage: K,
    value: Value<K>,
    version: usize,
}

/// Which effects reach `read` after these steps? Supply one snapshot and
/// path with proven aliases, mutation contracts and observation order. Mark
/// unknown writes, escapes, projection changes or opaque merges partial.
/// Limit the number of supplied steps with `budget`.
///
/// The result tracks provenance, not value equality. Use `Insert` only for
/// independent additive contributions, not removals or conflicting writes.
///
/// ```
/// use lintpile_core::{Inventory, writeback::{observe, Access, Step::*, Value}};
/// let path = [
///     (Root("inventory[0].hp", Value::Plain), 10),
///     (Bind {from: "inventory[0].hp", into: "tmp", access: Access::Copy}, 20),
///     (Write("tmp", Value::Plain), 25),
/// ];
/// let read = observe(&path, "inventory[0].hp", Inventory::Complete, 3).unwrap();
/// assert_eq!(read.events[2].storage, "tmp");
/// assert!(!read.events[2].contributes);
/// ```
pub fn observe<K: Ord + Copy, P>(
    steps: &[(Step<K>, P)],
    read: K,
    inventory: Inventory,
    budget: usize,
) -> Result<Observation<'_, K, P>, Unknown> {
    if inventory == Inventory::Partial {
        return Err(Unknown::Partial);
    }
    if steps.len() > budget {
        return Err(Unknown::Limit);
    }
    let mut frame = Values::<K, Cell<K>>::new();
    let mut events = Vec::with_capacity(steps.len());
    // Every produced version depends on at most two earlier versions.
    // Keep these edges once, not a growing set of origins in every copy.
    let mut parents = Vec::with_capacity(steps.len());
    for (version, &(step, ref site)) in steps.iter().enumerate() {
        let (storage, inputs) = apply(&mut frame, step, version)?;
        parents.push(inputs);
        events.push(Event {
            step,
            site,
            storage,
            contributes: false,
        });
    }
    let cell = frame.get(&read).ok_or(Unknown::Binding)?;
    events[cell.version].contributes = true;
    for (index, inputs) in parents.into_iter().enumerate().rev() {
        if events[index].contributes {
            for parent in inputs.into_iter().flatten() {
                events[parent].contributes = true;
            }
        }
    }
    Ok(Observation {
        storage: cell.storage,
        events,
    })
}

type Parents = [Option<usize>; 2];

fn apply<K: Ord + Copy>(
    frame: &mut Values<K, Cell<K>>,
    step: Step<K>,
    version: usize,
) -> Result<(K, Parents), Unknown> {
    let get = |key| frame.get(&key).copied().ok_or(Unknown::Binding);
    let mut parents = [None, None];
    let (key, storage, value) = match step {
        Step::Root(slot, value) => {
            fresh(frame, slot)?;
            (slot, slot, value)
        }
        Step::Bind { from, into, access } => {
            fresh(frame, into)?;
            let source = get(from)?;
            match access {
                Access::Borrow => {
                    frame.alias(into, from);
                    return Ok((source.storage, parents));
                }
                Access::Dereference => {
                    let Value::Link(target) = source.value else {
                        return Err(Unknown::Shape);
                    };
                    let storage = get(target)?.storage;
                    frame.alias(into, target);
                    return Ok((storage, parents));
                }
                Access::Copy | Access::DefensiveCopy | Access::ContainerCopy => {
                    parents[0] = Some(source.version);
                    (into, into, source.value)
                }
            }
        }
        Step::Write(to, value) => {
            let cell = get(to)?;
            compatible(cell.value, value)?;
            (to, cell.storage, value)
        }
        Step::Insert(to) => {
            let cell = get(to)?;
            compatible(cell.value, Value::Set)?;
            parents[0] = Some(cell.version);
            (to, cell.storage, cell.value)
        }
        Step::Transfer { from, to, mode } => {
            let source = get(from)?;
            let cell = get(to)?;
            compatible(cell.value, source.value)?;
            parents[0] = Some(source.version);
            if mode == TransferMode::Union {
                compatible(cell.value, Value::Set)?;
                parents[1] = Some(cell.version);
            }
            (to, cell.storage, source.value)
        }
    };
    if let Value::Link(target) = value {
        get(target)?;
    }
    frame.set(
        key,
        Cell {
            storage,
            value,
            version,
        },
    );
    Ok((storage, parents))
}

fn fresh<K: Ord + Copy>(frame: &Values<K, Cell<K>>, key: K) -> Result<(), Unknown> {
    if frame.get(&key).is_some() {
        return Err(Unknown::Binding);
    }
    Ok(())
}

fn compatible<K: Copy>(left: Value<K>, right: Value<K>) -> Result<(), Unknown> {
    if std::mem::discriminant(&left) == std::mem::discriminant(&right) {
        Ok(())
    } else {
        Err(Unknown::Shape)
    }
}
