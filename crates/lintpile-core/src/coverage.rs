//! Check one requirement across a finite set of legal cases. Resolve alternative
//! routes **within** each case before comparing cases. No solver or scheduling.

use std::collections::BTreeMap;

use crate::Inventory;

/// Evidence for a single requirement in a single case. A missing route must be
/// ruled out, not just unobserved. Payloads can be borrowed source locations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Coverage<H, M = ()> {
    Covered(H),
    Missing(M),
    Unknown,
}

impl<H, M> Coverage<H, M> {
    /// Both steps must hold for this route. Keep both sites on success or
    /// the first proven blocker. Unknown steps cannot repair a broken route.
    pub fn and<T>(self, next: Coverage<T, M>) -> Coverage<(H, T), M> {
        match (self, next) {
            (Self::Missing(gap), _) | (_, Coverage::Missing(gap)) => Coverage::Missing(gap),
            (Self::Unknown, _) | (_, Coverage::Unknown) => Coverage::Unknown,
            (Self::Covered(a), Coverage::Covered(b)) => Coverage::Covered((a, b)),
        }
    }

    /// Either route suffices. Prefer the first witness at equal certainty.
    /// Supply routes in stable order; do not combine unrelated targets or jobs.
    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (hit @ Self::Covered(_), _) | (_, hit @ Self::Covered(_)) => hit,
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (gap @ Self::Missing(_), Self::Missing(_)) => gap,
        }
    }
}

/// First example of each outcome in case-key order. A concrete gap stands
/// even if another case is unknown or the caller stopped enumerating cases.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Comparison<C, H, M> {
    pub covered: Option<(C, H)>,
    pub missing: Option<(C, M)>,
    pub unknown: Option<C>,
    /// Partial if any case is uncertain, the input is partial or no case ran.
    pub inventory: Inventory,
}

impl<C, H, M> Comparison<C, H, M> {
    pub fn all_covered(&self) -> bool {
        self.inventory == Inventory::Complete && self.missing.is_none()
    }
}

/// Supply a unique stable ID for each legal case where the requirement applies.
/// Keep unknown cases; use `Partial` for omitted cases or an exhausted budget.
/// This visits each case once and retains at most three witnesses.
///
/// ```
/// use std::collections::BTreeMap;
/// use lintpile_core::{coverage::{compare, Coverage}, Inventory};
///
/// // A local producer or a relay can supply the same metadata on this target.
/// let cases = BTreeMap::from([("local", true), ("remote", false)]);
/// let evidence = compare(&cases, Inventory::Complete, |&local| {
///     let producer = if local { Coverage::Covered("callback") } else { Coverage::Missing(()) };
///     producer.or(Coverage::Missing(())) // No relay configured.
/// });
/// assert_eq!(evidence.missing, Some((&"remote", ())));
/// assert_eq!(evidence.covered, Some((&"local", "callback")));
/// ```
pub fn compare<'a, C, T, H, M>(
    cases: &'a BTreeMap<C, T>,
    inventory: Inventory,
    mut check: impl FnMut(&'a T) -> Coverage<H, M>,
) -> Comparison<&'a C, H, M> {
    let mut result = Comparison {
        covered: None,
        missing: None,
        unknown: None,
        inventory: if cases.is_empty() {
            Inventory::Partial
        } else {
            inventory
        },
    };
    for (id, case) in cases {
        match check(case) {
            Coverage::Covered(hit) => {
                result.covered.get_or_insert((id, hit));
            }
            Coverage::Missing(gap) => {
                result.missing.get_or_insert((id, gap));
            }
            Coverage::Unknown => {
                result.unknown.get_or_insert(id);
                result.inventory = Inventory::Partial;
            }
        }
    }
    result
}
