//! Complete serialized Unreal header imports, never mount resolution or graph edges.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Imports {
    pub imported_packages: BTreeSet<String>,
    pub has_object_redirector: bool,
}

const FILES: usize = 1024;
const NAMES: usize = 32_768;
const BYTES: usize = 1024 * 1024;
type Entries = BTreeMap<String, Imports>;

#[derive(Default)]
struct Generation {
    current: Entries,
    names: usize,
    bytes: usize,
    full: bool,
}

impl Generation {
    // Don't let parallel observation order decide which subset survives overflow.
    fn retain(&mut self, key: String, imports: &Imports) {
        if self.full || self.current.contains_key(&key) {
            return;
        }
        self.names += imports.imported_packages.len();
        self.bytes += imports
            .imported_packages
            .iter()
            .map(String::len)
            .sum::<usize>();
        if self.current.len() >= FILES || self.names > NAMES || self.bytes > BYTES {
            self.full = true;
            self.current.clear();
        } else {
            self.current.insert(key, imports.clone());
        }
    }
}

/// A trusted host restores only bounded, integrity-checked data from its own image.
/// Share the handle across selected files and companions of a single scan.
#[derive(Clone, Default)]
pub struct PackageImports {
    previous: Arc<Entries>,
    next: Arc<Mutex<Generation>>,
}

impl PackageImports {
    pub fn restore(previous: Entries) -> Self {
        if previous.len() > FILES
            || previous
                .values()
                .map(|v| v.imported_packages.len())
                .sum::<usize>()
                > NAMES
            || previous
                .values()
                .flat_map(|v| &v.imported_packages)
                .map(String::len)
                .sum::<usize>()
                > BYTES
            || previous
                .values()
                .flat_map(|v| &v.imported_packages)
                .any(|p| !p.starts_with('/'))
        {
            return Self::default();
        }
        Self {
            previous: Arc::new(previous),
            ..Self::default()
        }
    }

    /// Drain once after workspace checks. Never carry unrequested entries forward.
    pub fn take_current(&self) -> Entries {
        self.next
            .lock()
            .map_or_default(|mut state| std::mem::take(&mut state.current))
    }

    /// Errors (including incomplete import tables) are never retained.
    pub fn observe<E>(
        &self,
        prefix: &[u8],
        extract: impl FnOnce() -> Result<Imports, E>,
    ) -> Result<Imports, E> {
        let mut hash = blake3::Hasher::new_derive_key("lintpile.unreal.header-imports.v1");
        let key = hash.update(prefix).finalize().to_string();
        let imports = match self.previous.get(&key) {
            Some(value) => value.clone(),
            None => extract()?,
        };
        if let Ok(mut next) = self.next.lock() {
            next.retain(key, &imports);
        }
        Ok(imports)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_changes_and_partial_reads_cannot_reuse_complete_observations() {
        let first = PackageImports::default();
        let extract = || {
            Ok::<_, ()>(Imports {
                imported_packages: BTreeSet::from(["/Game/P".to_owned()]),
                has_object_redirector: true,
            })
        };
        assert!(first.observe(b"AB", extract).is_ok());
        let warm = PackageImports::restore(first.take_current());
        for prefix in [b"A".as_slice(), b"AC"] {
            assert!(warm.observe(prefix, || Err(())).is_err());
        }
        assert!(warm.take_current().is_empty());
        assert!(warm
            .observe(b"AB", || Err(()))
            .is_ok_and(|v| v.has_object_redirector && v.imported_packages.contains("/Game/P")));
    }

    #[test]
    fn retention_overflow_does_not_change_results_or_publish_a_racing_subset() {
        let cache = PackageImports::default();
        for index in 0..=FILES {
            let result = cache.observe(&index.to_le_bytes(), || Ok::<_, ()>(Imports::default()));
            assert!(result.is_ok());
        }
        assert!(cache.take_current().is_empty());
        for names in [
            BTreeSet::from([format!("/{}", "x".repeat(BYTES))]),
            (0..=NAMES).map(|n| format!("/{n}")).collect(),
        ] {
            let cache = PackageImports::default();
            assert!(cache
                .observe(b"a", || Ok::<_, ()>(Imports {
                    imported_packages: names,
                    has_object_redirector: true
                }))
                .is_ok());
            assert!(cache.take_current().is_empty());
        }
    }
}
