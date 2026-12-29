//! Correlated paths to effective exits of a small, resolved helper. The
//! adapter supplies actual cleanup edges, immutable decision IDs and effects.
//! No guesses about exceptions, object separation or ownership transfer.

use std::collections::BTreeMap;

use crate::{values::Values, Inventory};

/// A resolved scalar or an identity read from named storage at this point.
#[derive(Clone, Copy, Debug)]
pub enum Operand<K, V> {
    Value(V),
    Load(K),
}

/// `Return` evaluates the payload now. Neither it nor `Throw` ends the
/// path: follow the supplied cleanup edges. A later throw replaces a pending
/// return. Assign a distinct identity to each successful acquisition.
#[derive(Clone, Copy, Debug)]
pub enum Effect<K, V> {
    Set { to: K, from: Operand<K, V> },
    Acquire(V),
    Release(Operand<K, V>),
    Return(Option<Operand<K, V>>),
    Throw,
}

/// Successors are indices in the same slice. Reuse a flag identity only for
/// the same immutable decision. Distinct flags must vary independently.
/// Resolve other constraints before constructing the graph.
#[derive(Clone, Copy, Debug)]
pub enum Node<F, K, V, P> {
    Test {
        flag: F,
        yes: usize,
        no: usize,
    },
    Apply {
        effect: Effect<K, V>,
        at: P,
        next: usize,
    },
    /// Completion after all enclosing cleanups. `at` is the fallthrough site.
    End {
        at: P,
    },
    /// Unresolved control or effects, including calls with unknown escapes.
    Opaque {
        at: P,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<V> {
    Fallthrough,
    Returned(Option<V>),
    Threw,
}

/// The acquisition and possible release, not a net count of operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lifetime<P> {
    pub acquired: P,
    pub released: Option<P>,
}

/// A concrete witness for every completion of the listed choices. Flags not
/// visited on the path are unconstrained. `path` includes the terminal node.
pub struct Exit<F, K, V, P> {
    pub choices: BTreeMap<F, bool>,
    pub path: Vec<usize>,
    pub outcome: Outcome<V>,
    pub at: P,
    pub handles: BTreeMap<V, Lifetime<P>>,
    values: Values<K, (V, Option<P>)>,
}

impl<F, K: Ord, V, P> Exit<F, K, V, P> {
    /// Final value and last assignment site (`None` for an unchanged input).
    /// Unknown storage isn't evidence of preservation.
    pub fn value(&self, key: &K) -> Option<&(V, Option<P>)> {
        self.values.get(key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    MissingNode,
    Cycle,
    Limit,
    Opaque,
    MissingValue,
    InvalidLifetime,
}

#[must_use]
pub struct Report<F, K, V, P> {
    pub exits: Vec<Exit<F, K, V, P>>,
    /// First incomplete node in traversal order. Other paths can still have
    /// proven violations. Never infer a universal guarantee from a prefix.
    pub first_gap: Option<(usize, Gap)>,
}

impl<F, K, V, P> Report<F, K, V, P> {
    pub fn inventory(&self) -> Inventory {
        if self.first_gap.is_some() {
            Inventory::Partial
        } else {
            Inventory::Complete
        }
    }
}

#[derive(Clone)]
struct Path<F, K, V, P> {
    choices: BTreeMap<F, bool>,
    visited: Vec<usize>,
    values: Values<K, (V, Option<P>)>,
    handles: BTreeMap<V, Lifetime<P>>,
    pending: Option<(Outcome<V>, P)>,
}

impl<F, K: Ord + Copy, V: Ord + Copy, P: Copy> Path<F, K, V, P> {
    fn read(&self, operand: Operand<K, V>) -> Result<V, Gap> {
        match operand {
            Operand::Value(value) => Ok(value),
            Operand::Load(key) => self.values.get(&key).map(|v| v.0).ok_or(Gap::MissingValue),
        }
    }

    fn apply(&mut self, effect: Effect<K, V>, at: P) -> Result<(), Gap> {
        match effect {
            Effect::Set { to, from } => self.values.set(to, (self.read(from)?, Some(at))),
            Effect::Acquire(id) => {
                if self
                    .handles
                    .insert(
                        id,
                        Lifetime {
                            acquired: at,
                            released: None,
                        },
                    )
                    .is_some()
                {
                    return Err(Gap::InvalidLifetime);
                }
            }
            Effect::Release(handle) => {
                let id = self.read(handle)?;
                let lifetime = self.handles.get_mut(&id).ok_or(Gap::InvalidLifetime)?;
                if lifetime.released.replace(at).is_some() {
                    return Err(Gap::InvalidLifetime);
                }
            }
            Effect::Return(payload) => {
                let value = payload.map(|v| self.read(v)).transpose()?;
                self.pending = Some((Outcome::Returned(value), at));
            }
            Effect::Throw => self.pending = Some((Outcome::Threw, at)),
        }
        Ok(())
    }

    fn finish(self, end: P) -> Exit<F, K, V, P> {
        let (outcome, at) = self.pending.unwrap_or((Outcome::Fallthrough, end));
        Exit {
            choices: self.choices,
            path: self.visited,
            outcome,
            at,
            handles: self.handles,
            values: self.values,
        }
    }
}

// Bound each fork's copied history independently of the global visit budget.
const MAX_PATH: usize = 128;
const MAX_INPUTS: usize = 128;

/// Enumerate a closed acyclic graph from `entry`, false before true. Give
/// every unknown successor a reachable `Opaque` node. Charge `budget` per
/// node visit across all paths, including repeated visits to a common suffix.
/// Up to 128 input slots and 128 nodes per path. Use small, interned keys and source witnesses.
///
/// ```
/// use lintpile_core::exits::{analyze, Node, Effect};
/// use std::collections::BTreeMap;
/// let nodes: [Node<&str, &str, u8, u8>; 3] = [
///     Node::Test { flag: "acquired", yes: 1, no: 2 },
///     Node::Apply { effect: Effect::Acquire(7), at: 10, next: 2 },
///     Node::End { at: 15 },
/// ];
/// let paths = analyze(&nodes, 0, &BTreeMap::new(), 10);
/// assert_eq!(paths.exits[1].handles[&7].acquired, 10);
/// ```
pub fn analyze<F: Ord + Copy, K: Ord + Copy, V: Ord + Copy, P: Copy>(
    nodes: &[Node<F, K, V, P>],
    entry: usize,
    initial: &BTreeMap<K, V>,
    mut budget: usize,
) -> Report<F, K, V, P> {
    if initial.len() > MAX_INPUTS {
        return Report {
            exits: Vec::new(),
            first_gap: Some((entry, Gap::Limit)),
        };
    }
    let mut values = Values::new();
    for (&key, &value) in initial {
        values.set(key, (value, None));
    }
    let start = Path {
        choices: BTreeMap::new(),
        visited: Vec::new(),
        values,
        handles: BTreeMap::new(),
        pending: None,
    };
    let mut work = vec![(entry, start)];
    let mut report = Report {
        exits: Vec::new(),
        first_gap: None,
    };
    while let Some((id, mut path)) = work.pop() {
        if budget == 0 {
            report.first_gap.get_or_insert((id, Gap::Limit));
            break;
        }
        budget -= 1;
        let node = match visit(nodes, id, &mut path.visited) {
            Ok(node) => node,
            Err(gap) => {
                report.first_gap.get_or_insert((id, gap));
                continue;
            }
        };
        match node {
            Node::Test { flag, yes, no } => {
                if let Some(&result) = path.choices.get(&flag) {
                    work.push((if result { yes } else { no }, path));
                } else {
                    let mut other = path.clone();
                    other.choices.insert(flag, true);
                    work.push((yes, other));
                    path.choices.insert(flag, false);
                    work.push((no, path));
                }
            }
            Node::Apply { effect, at, next } => match path.apply(effect, at) {
                Ok(()) => work.push((next, path)),
                Err(gap) => {
                    report.first_gap.get_or_insert((id, gap));
                }
            },
            Node::End { at } => report.exits.push(path.finish(at)),
            Node::Opaque { .. } => {
                report.first_gap.get_or_insert((id, Gap::Opaque));
            }
        }
    }
    report
}

fn visit<F: Copy, K: Copy, V: Copy, P: Copy>(
    nodes: &[Node<F, K, V, P>],
    id: usize,
    visited: &mut Vec<usize>,
) -> Result<Node<F, K, V, P>, Gap> {
    if visited.len() >= MAX_PATH {
        return Err(Gap::Limit);
    }
    if visited.contains(&id) {
        return Err(Gap::Cycle);
    }
    visited.push(id);
    nodes.get(id).copied().ok_or(Gap::MissingNode)
}
