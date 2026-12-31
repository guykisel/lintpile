//! Quantify a single row predicate in one explicit scope. Never pool
//! properties across records or count repeated IDs as distinct witnesses.
use std::collections::BTreeMap;

use crate::{coverage::Coverage, Inventory};

/// One stable record ID and the predicate evidence from that record.
#[derive(Debug, PartialEq, Eq)]
pub struct Witness<K, E> {
    pub id: K,
    pub evidence: E,
}

/// Refutation of an exact-one requirement. Two distinct witnesses suffice
/// even if other records are unknown.
#[derive(Debug, PartialEq, Eq)]
pub enum NonUnique<W> {
    Absent,
    Multiple(W, W),
}

/// Evidence in ID order. Unknown predicates and ambiguous identities are
/// separate from records omitted by the caller.
#[must_use]
pub struct Records<K, H, M> {
    inventory: Inventory,
    matches: Vec<Witness<K, H>>,
    contrary: Vec<Witness<K, M>>,
    unknown: Vec<K>,
    ambiguous: Vec<K>,
}

/// Supply `(scope, id, row)` triples. Check each unique in-scope ID once,
/// after rejecting duplicates (even identical ones) as ambiguous. Pass
/// references to borrow source evidence. `Partial` permits additional distinct
/// records, not revisions to confirmed rows. Mark uncertain rows `Unknown`.
pub fn inspect<S: Eq, K: Ord, T, H, M>(
    scope: &S,
    inventory: Inventory,
    rows: impl IntoIterator<Item = (S, K, T)>,
    mut check: impl FnMut(T) -> Coverage<H, M>,
) -> Records<K, H, M> {
    let mut selected = BTreeMap::new();
    for (group, id, row) in rows {
        if &group == scope {
            selected
                .entry(id)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(row));
        }
    }
    let mut result = Records {
        inventory,
        matches: Vec::new(),
        contrary: Vec::new(),
        unknown: Vec::new(),
        ambiguous: Vec::new(),
    };
    for (id, row) in selected {
        let Some(row) = row else {
            result.ambiguous.push(id);
            continue;
        };
        match check(row) {
            Coverage::Covered(evidence) => result.matches.push(Witness { id, evidence }),
            Coverage::Missing(evidence) => result.contrary.push(Witness { id, evidence }),
            Coverage::Unknown => result.unknown.push(id),
        }
    }
    result
}

impl<K, H, M> Records<K, H, M> {
    pub fn matches(&self) -> &[Witness<K, H>] {
        &self.matches
    }
    pub fn contrary(&self) -> &[Witness<K, M>] {
        &self.contrary
    }
    pub fn unknown(&self) -> &[K] {
        &self.unknown
    }
    pub fn ambiguous(&self) -> &[K] {
        &self.ambiguous
    }

    /// All supplied identities and decisions are certain and none were omitted.
    /// This includes a verified empty scope.
    pub fn complete(&self) -> bool {
        self.inventory == Inventory::Complete
            && self.unknown.is_empty()
            && self.ambiguous.is_empty()
    }

    /// At least one row matches. A verified empty scope fails.
    pub fn any(&self) -> Coverage<&Witness<K, H>> {
        match self.matches.first() {
            Some(hit) => Coverage::Covered(hit),
            None if self.complete() => Coverage::Missing(()),
            None => Coverage::Unknown,
        }
    }

    /// Is a branch active over the supplied legal cases? Unlike [`Self::any`],
    /// an empty domain cannot certify a contradiction. A hit still stands
    /// alongside incomplete evidence. See [`Self::matches`] for all active IDs.
    pub fn active(&self) -> Coverage<&Witness<K, H>> {
        if self.matches.is_empty() && self.contrary.is_empty() {
            Coverage::Unknown
        } else {
            self.any()
        }
    }

    /// Every row matches. A verified empty scope passes (if-present policy).
    pub fn all(&self) -> Coverage<(), &Witness<K, M>> {
        match self.contrary.first() {
            Some(miss) => Coverage::Missing(miss),
            None if self.complete() => Coverage::Covered(()),
            None => Coverage::Unknown,
        }
    }

    /// Exactly one row matches, not necessarily the only row present.
    pub fn exactly_one(&self) -> Coverage<&Witness<K, H>, NonUnique<&Witness<K, H>>> {
        match self.matches.as_slice() {
            [a, b, ..] => Coverage::Missing(NonUnique::Multiple(a, b)),
            [hit] if self.complete() => Coverage::Covered(hit),
            [] if self.complete() => Coverage::Missing(NonUnique::Absent),
            [] | [_] => Coverage::Unknown,
        }
    }
}
