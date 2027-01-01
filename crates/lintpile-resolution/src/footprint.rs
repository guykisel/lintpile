//! Compare the facts used by nominated operations within one scope. Callers
//! choose fact identity (field, signed predicate, resource, ...). Neither
//! shared facts nor equal sets imply equal behavior or design intent.
use lintpile_core::Inventory;
use petgraph::unionfind::UnionFind;
use std::collections::BTreeMap;

/// Keep all occurrences but treat repeated uses as one key. Mark unresolved
/// uses partial rather than dropping them to manufacture a difference.
pub struct Footprint<K, S> {
    pub inventory: Inventory,
    sites: BTreeMap<K, Vec<S>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Difference<'a, K, S> {
    pub left_only: BTreeMap<&'a K, &'a [S]>,
    pub right_only: BTreeMap<&'a K, &'a [S]>,
}

impl<K: Ord, S> Footprint<K, S> {
    pub fn new(inventory: Inventory) -> Self {
        Self {
            inventory,
            sites: BTreeMap::new(),
        }
    }

    pub fn record(&mut self, key: K, site: S) {
        self.sites.entry(key).or_default().push(site);
    }

    pub fn sites(&self) -> &BTreeMap<K, Vec<S>> {
        &self.sites
    }

    /// Compare one pair. The policy decides which operations should agree.
    pub fn difference<'a>(&'a self, other: &'a Self) -> Option<Difference<'a, K, S>> {
        if self.inventory == Inventory::Partial || other.inventory == Inventory::Partial {
            return None;
        }
        Some(Difference {
            left_only: self.only(other),
            right_only: other.only(self),
        })
    }

    fn only(&self, other: &Self) -> BTreeMap<&K, &[S]> {
        self.sites
            .iter()
            .filter(|(key, _)| !other.sites.contains_key(*key))
            .map(|(key, sites)| (key, sites.as_slice()))
            .collect()
    }
}

/// Connected components through selected facts, including isolated members.
/// A single representative per key avoids expanding a popular fact into a
/// clique. Order members and groups by member ID, not union-find roots.
pub fn groups<M: Ord + Clone, K: Ord, S>(
    members: &BTreeMap<M, Footprint<K, S>>,
    inventory: Inventory,
    include: impl Fn(&K) -> bool,
) -> Option<Vec<Vec<M>>> {
    if inventory == Inventory::Partial {
        return None;
    }
    let mut sets = UnionFind::<usize>::new(members.len());
    let mut previous_user = BTreeMap::new();
    for (index, facts) in members.values().enumerate() {
        if facts.inventory == Inventory::Partial {
            return None;
        }
        for key in facts.sites.keys().filter(|key| include(key)) {
            if let Some(previous) = previous_user.insert(key, index) {
                sets.union(previous, index);
            }
        }
    }
    let mut components = BTreeMap::<_, Vec<_>>::new();
    for (member, root) in members.keys().zip(sets.into_labeling()) {
        components.entry(root).or_default().push(member.clone());
    }
    let mut groups: Vec<_> = components.into_values().collect();
    groups.sort_unstable();
    Some(groups)
}
