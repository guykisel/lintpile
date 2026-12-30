//! Replay bounded reader operations over one caller-projected target snapshot.
//! No path normalization, engine assumptions, load success or diagnostic policy.
use lintpile_core::{Inventory, Location};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Visible,
    Hidden,
    Unknown,
}

/// One spelling through one access method. Retain hidden rows to explain
/// misses. Use partial inventory for unknown names or unbounded providers.
#[derive(Debug)]
pub struct Projection<A> {
    pub via: A,
    pub name: String,
    pub key: String,
    pub provider: String,
    pub availability: Availability,
    pub sites: Vec<Location>,
}

/// A listing keeps the actual name, not just the underlying logical key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub key: &'a str,
    pub provider: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Selection<'a> {
    Found(&'a str),
    Missing,
    Ambiguous(BTreeSet<&'a str>),
    Incomplete,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Observation<'a> {
    /// None means incomplete, not empty.
    Listing(Option<BTreeSet<Entry<'a>>>),
    Exists {
        name: String,
        answer: Option<bool>,
    },
    Select {
        name: String,
        answer: Selection<'a>,
    },
}

/// Evidence includes filtered or unavailable projections and the use site.
/// Keep caller-supplied inventory and configuration dependencies even when
/// the listing is empty and there are no provider sites.
#[derive(Debug)]
pub struct Step<'a, A> {
    pub via: A,
    pub at: Location,
    pub rows: Vec<&'a Projection<A>>,
    pub observed: Observation<'a>,
}

/// One execution, with branching controlled by the adapter. Supply a small
/// bounded slice (linear scan per step) for the relevant namespaces only.
pub struct Reader<'a, A> {
    rows: &'a [Projection<A>],
    inventory: Inventory,
    steps: Vec<Step<'a, A>>,
}

impl<'a, A: Copy + Eq> Reader<'a, A> {
    pub fn new(rows: &'a [Projection<A>], inventory: Inventory) -> Self {
        Self {
            rows,
            inventory,
            steps: Vec::new(),
        }
    }

    pub fn steps(&self) -> &[Step<'a, A>] {
        &self.steps
    }

    /// Index into the two traces, including the first extra step. Compare
    /// reader-visible results and identities, not offsets or evidence order.
    pub fn first_difference(&self, other: &Reader<'_, A>) -> Option<usize> {
        self.steps
            .iter()
            .zip(&other.steps)
            .position(|(a, b)| a.via != b.via || a.observed != b.observed)
            .or_else(|| {
                (self.steps.len() != other.steps.len())
                    .then_some(self.steps.len().min(other.steps.len()))
            })
    }

    /// The caller supplies directory and filter semantics on projected names.
    pub fn list(
        &mut self,
        via: A,
        at: Location,
        accept: impl Fn(&str) -> bool,
    ) -> Option<BTreeSet<Entry<'a>>> {
        let rows: Vec<_> = self.rows.iter().filter(|r| r.via == via).collect();
        let mut entries = BTreeSet::new();
        let mut complete = self.inventory == Inventory::Complete;
        for r in &rows {
            if accept(&r.name) {
                match r.availability {
                    Availability::Visible => {
                        entries.insert(Entry {
                            name: &r.name,
                            key: &r.key,
                            provider: &r.provider,
                        });
                    }
                    Availability::Hidden => {}
                    Availability::Unknown => complete = false,
                }
            }
        }
        let answer = complete.then_some(entries);
        self.steps.push(Step {
            via,
            at,
            rows,
            observed: Observation::Listing(answer.clone()),
        });
        answer
    }

    fn matches(&self, via: A, name: &str) -> Vec<&'a Projection<A>> {
        self.rows
            .iter()
            .filter(|r| r.via == via && r.name == name)
            .collect()
    }

    /// Existence needs only one witness, even if selection would be ambiguous.
    pub fn exists(&mut self, via: A, name: &str, at: Location) -> Option<bool> {
        let rows = self.matches(via, name);
        let answer = if rows.iter().any(|r| r.availability == Availability::Visible) {
            Some(true)
        } else if self.inventory == Inventory::Partial
            || rows.iter().any(|r| r.availability == Availability::Unknown)
        {
            None
        } else {
            Some(false)
        };
        self.steps.push(Step {
            via,
            at,
            rows,
            observed: Observation::Exists {
                name: name.into(),
                answer,
            },
        });
        answer
    }

    /// Try priority tiers in reader order. Only a definite miss permits
    /// fallback. Within a tier, distinct visible providers conflict.
    pub fn first<'n>(
        &mut self,
        attempts: impl IntoIterator<Item = (A, &'n str, Location)>,
    ) -> Selection<'a> {
        for (via, name, at) in attempts {
            let rows = self.matches(via, name);
            let visible: BTreeSet<_> = rows
                .iter()
                .filter(|r| r.availability == Availability::Visible)
                .map(|r| r.provider.as_str())
                .collect();
            let answer = if visible.len() > 1 {
                Selection::Ambiguous(visible)
            } else if self.inventory == Inventory::Partial
                || rows.iter().any(|r| {
                    r.availability == Availability::Unknown
                        && !visible.contains(r.provider.as_str())
                })
            {
                Selection::Incomplete
            } else {
                visible
                    .first()
                    .map_or(Selection::Missing, |id| Selection::Found(id))
            };
            self.steps.push(Step {
                via,
                at,
                rows,
                observed: Observation::Select {
                    name: name.into(),
                    answer: answer.clone(),
                },
            });
            if answer != Selection::Missing {
                return answer;
            }
        }
        Selection::Missing
    }
}
