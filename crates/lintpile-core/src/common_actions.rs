//! Choose once, using only what is observable at commitment. Unlike
//! [per-case coverage](crate::coverage), an action must work across *all*
//! feasible cases with the same history. No planning or timing inference.
use crate::{coverage::Coverage, Inventory};
use std::collections::{BTreeMap, BTreeSet};

/// One feasible row. Supply the full observable history (including any
/// earlier cues), an exact set of acceptable actions, and its source.
/// Absence from `allowed` must be a confirmed exclusion, not missing data.
pub struct Case<H, A, E> {
    pub history: H,
    pub allowed: BTreeSet<A>,
    pub evidence: E,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Conflict<'a, A, E> {
    /// No action works even with perfect information.
    NoMove(&'a E),
    /// Every action is ruled out by a cited row. The distinct rows are
    /// inclusion-minimal, not necessarily the fewest possible.
    Incompatible { excluded_by: BTreeMap<&'a A, &'a E> },
}

pub type Choices<'a, A, E> = Coverage<BTreeSet<&'a A>, Conflict<'a, A, E>>;

/// Group exact rows by history. Pass `None` for an incomplete action
/// universe. No universe, inconsistent rows or no cases yield no report.
/// Omit unresolved rows (including unknown observations) and mark the case
/// inventory partial: they could invalidate a choice but not repair a conflict.
///
/// Supply rows in stable source order. For R rows and A actions this does
/// O(R × A) ordered-set lookups, not a search through subsets or strategies.
#[must_use]
pub fn common<'a, H: Ord, A: Ord, E>(
    universe: Option<&'a BTreeSet<A>>,
    rows: &'a [Case<H, A, E>],
    inventory: Inventory,
) -> Option<BTreeMap<&'a H, Choices<'a, A, E>>> {
    let actions = universe?;
    if rows.is_empty() || rows.iter().any(|row| !row.allowed.is_subset(actions)) {
        return None;
    }
    let mut groups = BTreeMap::new();
    for row in rows {
        groups
            .entry(&row.history)
            .or_insert_with(Vec::new)
            .push(row);
    }
    Some(
        groups
            .into_iter()
            .map(|(history, group)| (history, resolve(actions, group, inventory)))
            .collect(),
    )
}

fn resolve<'a, H, A: Ord, E>(
    actions: &'a BTreeSet<A>,
    mut group: Vec<&'a Case<H, A, E>>,
    inventory: Inventory,
) -> Choices<'a, A, E> {
    if let Some(dead) = group.iter().find(|row| row.allowed.is_empty()) {
        return Coverage::Missing(Conflict::NoMove(&dead.evidence));
    }
    let mut blockers: BTreeMap<_, _> = actions
        .iter()
        .map(|action| {
            let count = group
                .iter()
                .filter(|row| !row.allowed.contains(action))
                .count();
            (action, count)
        })
        .collect();
    let choices: BTreeSet<_> = blockers
        .iter()
        .filter_map(|(&action, &count)| (count == 0).then_some(action))
        .collect();
    if !choices.is_empty() {
        return match inventory {
            Inventory::Complete => Coverage::Covered(choices),
            Inventory::Partial => Coverage::Unknown,
        };
    }

    // Prefer earlier evidence. A row needed now is the sole blocker for
    // some action; further deletions cannot make that row redundant.
    group.reverse();
    group.retain(|row| {
        if blockers
            .iter()
            .any(|(&a, &n)| n == 1 && !row.allowed.contains(a))
        {
            return true;
        }
        for (&action, count) in &mut blockers {
            if !row.allowed.contains(action) {
                *count -= 1;
            }
        }
        false
    });
    let mut excluded_by = BTreeMap::new();
    for row in group.into_iter().rev() {
        for action in actions.difference(&row.allowed) {
            excluded_by.entry(action).or_insert(&row.evidence);
        }
    }
    Coverage::Missing(Conflict::Incompatible { excluded_by })
}
