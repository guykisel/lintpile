//! Resolve references when a key must identify exactly one active provider.
//!
//! Build one index per target, namespace and snapshot. The caller supplies
//! authoritative membership separately from what it could read. Adding a
//! provider can introduce a conflict but cannot override an earlier definition.
//! Do not use this for ordered search paths or multiple legal writers.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::Location;

/// All declaration sites for the same key in one provider.
#[derive(Debug, PartialEq, Eq)]
pub struct Candidate<'a, P> {
    pub provider: &'a P,
    pub sites: &'a [Location],
}

/// Evidence for the caller's reference, not a diagnostic or an engine verdict.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Resolution<'a, P> {
    /// The adapter cannot interpret this reference under the index's contract.
    Unsupported,
    Missing,
    Unique(Candidate<'a, P>),
    /// Even a complete inspection cannot restore uniqueness.
    Ambiguous {
        matches: &'a BTreeMap<P, Vec<Location>>,
        unexamined: &'a BTreeSet<P>,
    },
    /// Another definition could change the answer.
    Incomplete {
        visible: Option<Candidate<'a, P>>,
        unexamined: &'a BTreeSet<P>,
    },
}

/// Index definitions once, independently of which rules query them.
pub struct ProviderIndex<K, P> {
    definitions: BTreeMap<K, BTreeMap<P, Vec<Location>>>,
    unexamined: BTreeSet<P>,
}

impl<K: Ord, P: Ord> ProviderIndex<K, P> {
    /// Visit each active provider once. Project already supplied records:
    /// return `Some(vec![])` for an inspected provider with no declarations,
    /// `None` for absent or unreadable evidence. Do not infer membership from
    /// the visible records. Rebuild after coverage or target changes too.
    ///
    /// ```
    /// use std::collections::BTreeSet;
    /// use lintpile_resolution::references::xml_task;
    /// use lintpile_resolution::resolution::{ProviderIndex, Resolution};
    /// use lintpile_core::Location;
    ///
    /// let active = BTreeSet::from(["tools", "extension"]);
    /// let tasks = ProviderIndex::for_target(&active, |&id| match id {
    ///     "tools" => Some(vec![("Cook".to_owned(), Location::file("Cook.cs"))]),
    ///     _ => None, // The extension's registrations were not inspected.
    /// });
    /// assert!(matches!(xml_task(&tasks, None, "Cook"),
    ///     Resolution::Incomplete { visible: Some(_), .. }));
    /// ```
    pub fn for_target(
        active: &BTreeSet<P>,
        mut inspect: impl FnMut(&P) -> Option<Vec<(K, Location)>>,
    ) -> Self
    where
        P: Clone,
    {
        let mut index = Self {
            definitions: BTreeMap::new(),
            unexamined: BTreeSet::new(),
        };
        for provider in active {
            let Some(records) = inspect(provider) else {
                index.unexamined.insert(provider.clone());
                continue;
            };
            for (key, site) in records {
                index
                    .definitions
                    .entry(key)
                    .or_default()
                    .entry(provider.clone())
                    .or_default()
                    .push(site);
            }
        }
        index
    }

    /// Query a supported key. Adapters keep the use site and return
    /// [`Resolution::Unsupported`] without querying for other forms.
    pub fn resolve<Q: Ord + ?Sized>(&self, key: &Q) -> Resolution<'_, P>
    where
        K: Borrow<Q>,
    {
        let unexamined = &self.unexamined;
        let visible = if let Some(matches) = self.definitions.get(key) {
            if matches.len() > 1 {
                return Resolution::Ambiguous {
                    matches,
                    unexamined,
                };
            }
            matches
                .first_key_value()
                .map(|(provider, sites)| Candidate { provider, sites })
        } else {
            None
        };
        if unexamined.is_empty() {
            visible.map_or(Resolution::Missing, Resolution::Unique)
        } else {
            Resolution::Incomplete {
                visible,
                unexamined,
            }
        }
    }
}
