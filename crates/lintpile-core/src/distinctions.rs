//! Distinguish checkpoints by future behavior, independently of how they
//! are encoded. Then ask which combinations of exact facts separate every
//! conflicting pair. Neither operation runs a loader or infers reachability.
use crate::{coverage::Coverage, Inventory};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet, VecDeque};

/// Output on the edge, not a property of the successor. Evidence can be a
/// source location or a borrowed handle; it is not compared as output.
#[derive(Debug)]
pub struct Effect<S, O, E> {
    pub next: S,
    pub output: O,
    pub site: E,
}

pub enum Transition<S, O, E> {
    Emit(Effect<S, O, E>),
    /// Outside the legal input language. To compare observable rejection,
    /// emit it as an output instead.
    Illegal,
    Unknown,
}

#[derive(Debug)]
pub struct Step<S, I, O, E> {
    pub from: (S, S),
    pub input: I,
    pub left: Effect<S, O, E>,
    pub right: Effect<S, O, E>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Minimality {
    Shortest,
    /// A shorter word might exist outside the explored model.
    UpperBound,
}

#[derive(Debug)]
pub struct Difference<S, I, O, E> {
    /// Equal-output steps, in execution order.
    pub prefix: Vec<Step<S, I, O, E>>,
    pub first: Step<S, I, O, E>,
    pub minimality: Minimality,
}

type Predecessors<S, I, O, E> = BTreeMap<(S, S), Option<Step<S, I, O, E>>>;

const MAX_PAIRS: usize = 1024;
const MAX_STEPS: usize = 128;

/// Compare deterministic states under the same future inputs. Supply an
/// explicit alphabet (up to 32 symbols, ordered by `Ord`) and mark it
/// partial if symbols may be missing. State must include all relevant history.
///
/// Missing agreement carries both traces up to the first discrepancy. Covered
/// requires exhaustive agreement over common legal words. Unknown transitions
/// and limits (1024 pairs, 128 steps per trace) never certify agreement.
pub fn agreement<S: Copy + Ord, I: Copy + Ord, O: Eq, E>(
    start: (S, S),
    alphabet: &BTreeSet<I>,
    inventory: Inventory,
    transition: impl Fn(S, I) -> Transition<S, O, E>,
) -> Coverage<(), Difference<S, I, O, E>> {
    use Transition::{Emit, Illegal, Unknown};
    if alphabet.len() > 32 {
        return Coverage::Unknown;
    }
    // Earliest length at which unexplored behavior could disagree. A gap
    // at the same depth as a witness cannot shorten it.
    let mut gap = if inventory == Inventory::Partial {
        1
    } else {
        usize::MAX
    };
    let mut previous = Predecessors::<S, I, O, E>::from([(start, None)]);
    let mut queue = VecDeque::from([(start, 1)]);
    while let Some((from, depth)) = queue.pop_front() {
        for &input in alphabet {
            let (left, right) = match (transition(from.0, input), transition(from.1, input)) {
                (Illegal, _) | (_, Illegal) => continue,
                (Unknown, _) | (_, Unknown) => {
                    gap = gap.min(depth);
                    continue;
                }
                (Emit(l), Emit(r)) => (l, r),
            };
            let step = Step {
                from,
                input,
                left,
                right,
            };
            // Even a self-loop or an edge into a previously visited pair can
            // emit a different result. Check before deduplicating successors.
            if step.left.output != step.right.output {
                return Coverage::Missing(reconstruct(previous, step, gap));
            }
            let next = (step.left.next, step.right.next);
            if previous.contains_key(&next) {
                continue;
            }
            if previous.len() >= MAX_PAIRS || depth == MAX_STEPS {
                gap = gap.min(depth + 1);
                continue;
            }
            previous.insert(next, Some(step));
            queue.push_back((next, depth + 1));
        }
    }
    if gap == usize::MAX {
        Coverage::Covered(())
    } else {
        Coverage::Unknown
    }
}

fn reconstruct<S: Copy + Ord, I, O, E>(
    mut previous: Predecessors<S, I, O, E>,
    first: Step<S, I, O, E>,
    earliest_gap: usize,
) -> Difference<S, I, O, E> {
    let mut prefix = Vec::new();
    let mut cursor = first.from;
    while let Some(Some(edge)) = previous.remove(&cursor) {
        cursor = edge.from;
        prefix.push(edge);
    }
    prefix.reverse();
    // Only a gap in the equal-output prefix can shorten this witness.
    let minimality = if prefix.len() < earliest_gap {
        Minimality::Shortest
    } else {
        Minimality::UpperBound
    };
    Difference {
        prefix,
        first,
        minimality,
    }
}

#[derive(Debug)]
pub struct Conflict<F, W> {
    pub differing: BTreeSet<F>,
    pub witness: W,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Alternatives<F> {
    /// Inclusion-minimal, not cheapest. No conflicts yields the singleton
    /// family containing the empty set. An empty family means impossible.
    Complete(BTreeSet<BTreeSet<F>>),
    Incomplete,
    OutputLimit,
}

/// A representation fails on any witnessed pair for which it preserves
/// none of the differing facts. The report does not validate reconstruction.
#[derive(Debug)]
pub struct Report<S, F, W> {
    pub conflicts: BTreeMap<(S, S), Conflict<F, W>>,
    pub alternatives: Alternatives<F>,
}

/// Supply up to 16 reachable checkpoints, up to 12 exact facts (including
/// derived facts) and a symmetric observer such as [`agreement`]. None
/// means empty checkpoint input or oversized inputs. Missing checkpoints
/// or undecided pairs preclude a sufficiency claim. Keep concrete witnesses
/// even if the family exceeds 128 answers.
#[must_use]
pub fn analyze<S: Copy + Ord, F: Copy + Ord, V: Eq, W>(
    checkpoints: &BTreeSet<S>,
    inventory: Inventory,
    fields: &BTreeSet<F>,
    read: impl Fn(S, F) -> V,
    compare: impl Fn((S, S)) -> Coverage<(), W>,
) -> Option<Report<S, F, W>> {
    if checkpoints.is_empty() || checkpoints.len() > 16 || fields.len() > 12 {
        return None;
    }
    let mut conflicts = BTreeMap::new();
    let mut complete = inventory == Inventory::Complete;
    for (index, &a) in checkpoints.iter().enumerate() {
        for &b in checkpoints.iter().skip(index + 1) {
            match compare((a, b)) {
                Coverage::Covered(()) => {}
                Coverage::Unknown => complete = false,
                Coverage::Missing(witness) => {
                    let differing = fields
                        .iter()
                        .copied()
                        .filter(|&f| read(a, f) != read(b, f))
                        .collect();
                    conflicts.insert((a, b), Conflict { differing, witness });
                }
            }
        }
    }
    let alternatives = if complete {
        minimal(fields, conflicts.values().map(|c| &c.differing))
    } else {
        Alternatives::Incomplete
    };
    Some(Report {
        conflicts,
        alternatives,
    })
}

fn minimal<'a, F: Copy + Ord + 'a>(
    fields: &BTreeSet<F>,
    constraints: impl Iterator<Item = &'a BTreeSet<F>>,
) -> Alternatives<F> {
    let required: BTreeSet<_> = constraints.collect();
    let mut answers = BTreeSet::new();
    // Every proper subset has a smaller mask. A hit is minimal exactly
    // when no earlier minimal hit is contained in it.
    for mask in 0..(1usize << fields.len()) {
        let candidate: BTreeSet<_> = fields
            .iter()
            .enumerate()
            .filter_map(|(i, &f)| (mask & (1 << i) != 0).then_some(f))
            .collect();
        if required.iter().all(|set| !set.is_disjoint(&candidate))
            && !answers.iter().any(|set| candidate.is_superset(set))
        {
            if answers.len() == 128 {
                return Alternatives::OutputLimit;
            }
            answers.insert(candidate);
        }
    }
    Alternatives::Complete(answers)
}

/// Two reachable cases with the same reader inputs but different required answers.
#[derive(Debug, PartialEq, Eq)]
pub struct Collision<S, V, D> {
    pub observation: V,
    pub first: (S, D),
    pub second: (S, D),
}

/// Can one fixed observation determine the required decision? Supply unique
/// case IDs in one scope. Return **all** reader inputs (including side channels)
/// and the independently required answer. Return `None` for uncertain reachability,
/// unresolved bindings, incomplete observations or unknown requirements.
///
/// The first contradiction in ID order survives gaps elsewhere. Agreement needs
/// a nonempty exhaustive domain. It says nothing about the actual reader's code.
/// Unlike [`analyze`], this indexes one representative per observation instead
/// of enumerating pairs and alternative field sets.
pub fn preserves<'a, S, T, V: Ord, D: Eq>(
    cases: &'a BTreeMap<S, T>,
    inventory: Inventory,
    observe: impl Fn(&'a T) -> Option<(V, D)>,
) -> Coverage<(), Collision<&'a S, V, D>> {
    let mut complete = inventory == Inventory::Complete && !cases.is_empty();
    let mut seen = BTreeMap::new();
    for (id, case) in cases {
        let Some((observation, decision)) = observe(case) else {
            complete = false;
            continue;
        };
        match seen.entry(observation) {
            Entry::Vacant(slot) => {
                slot.insert((id, decision));
            }
            Entry::Occupied(slot) if slot.get().1 != decision => {
                let (observation, first) = slot.remove_entry();
                return Coverage::Missing(Collision {
                    observation,
                    first,
                    second: (id, decision),
                });
            }
            Entry::Occupied(_) => {}
        }
    }
    if complete {
        Coverage::Covered(())
    } else {
        Coverage::Unknown
    }
}
