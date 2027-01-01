//! Snapshot-local script observations. Only source ranges and slots in a
//! specific ordered API vocabulary; never keys, decisions or source buffers.
use crate::Span;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Call {
    pub api: usize,
    pub statement: bool,
    /// Token and content of the first plain string. None includes dynamic arguments.
    pub literal: Option<(Span, Span)>,
    pub binding: Option<Span>,
}

const FILES: usize = 256;
const ROWS: usize = 16384;

type Entries = BTreeMap<String, Vec<Call>>;

#[derive(Default)]
struct State {
    previous: Entries,
    current: BTreeMap<String, Arc<Vec<Call>>>,
    rows: usize,
}

/// Start fresh for every engine invocation. Share across scoped graph views,
/// not via the linter instance (which may outlive a workspace).
#[derive(Clone, Default)]
pub struct ScriptCalls(Arc<Mutex<State>>);

impl ScriptCalls {
    /// A trusted host may restore a bounded projection from the same executable.
    /// Never transfer an unrequested entry to the next generation.
    pub fn restore(&self, entries: BTreeMap<String, Vec<Call>>) {
        if entries.len() <= FILES
            && entries.values().map(Vec::len).sum::<usize>() <= ROWS
            && let Ok(mut state) = self.0.lock()
        {
            state.previous = entries;
        }
    }

    pub fn snapshot(&self) -> BTreeMap<String, Vec<Call>> {
        self.0.lock().map_or_default(|state| {
            state
                .current
                .iter()
                .map(|(k, v)| (k.clone(), v.as_ref().clone()))
                .collect()
        })
    }

    /// The caller supplies the Python extractor, including nested calls and
    /// local bindings. Slots refer to the exact sequence, not just its length.
    pub fn python(
        &self,
        text: &str,
        apis: &[&str],
        extract: impl FnOnce() -> Option<Vec<Call>>,
    ) -> Option<Arc<Vec<Call>>> {
        let mut hash = blake3::Hasher::new_derive_key("lintpile.python.calls.v1");
        for api in apis {
            hash.update(&api.len().to_le_bytes()).update(api.as_bytes());
        }
        let key = hash
            .update(blake3::hash(text.as_bytes()).as_bytes())
            .finalize()
            .to_string();
        let Ok(mut state) = self.0.lock() else {
            return extract().map(Arc::new);
        };
        if let Some(rows) = state.current.get(&key) {
            return Some(Arc::clone(rows));
        }
        let valid = |s: Span| text.get(s.start..s.end).is_some();
        let restored = state.previous.remove(&key).filter(|rows| {
            rows.iter().all(|r| {
                r.api < apis.len()
                    && r.binding.is_none_or(valid)
                    && r.literal.is_none_or(|(t, c)| {
                        valid(t) && valid(c) && t.start <= c.start && c.end <= t.end
                    })
            }) && rows
                .iter()
                .filter(|r| r.statement)
                .filter_map(|r| r.literal.map(|(t, _)| t.start))
                .is_sorted()
        });
        drop(state);
        let rows = Arc::new(restored.or_else(extract)?);
        if let Ok(mut state) = self.0.lock()
            && state.current.len() < FILES
            && state.rows + rows.len() <= ROWS
        {
            state.rows += rows.len();
            state.current.insert(key, Arc::clone(&rows));
        }
        Some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_requires_the_same_source_vocabulary_and_valid_byte_ranges() {
        let cache = ScriptCalls::default();
        let source = "é";
        let api = ["read", "write"];
        let row = Call {
            api: 1,
            statement: true,
            literal: None,
            binding: Some(Span::new(0, 2)),
        };
        let original = cache.python(source, &api, || Some(vec![row])).unwrap();
        let reused = cache
            .python(source, &api, || panic!("same invocation"))
            .unwrap();
        assert!(Arc::ptr_eq(&original, &reused));
        let previous = cache.snapshot();
        let next = ScriptCalls::default();
        next.restore(previous.clone());
        assert!(next.python("ee", &api, || None).is_none());
        assert!(next.python(source, &["write", "read"], || None).is_none());
        assert_eq!(
            next.python(source, &api, || panic!("restored"))
                .unwrap()
                .len(),
            1
        );
        for (slot, end) in [(2, 2), (1, 1), (1, 3)] {
            let mut broken = previous.clone();
            let bad = &mut broken.values_mut().next().unwrap()[0];
            bad.api = slot;
            bad.binding = Some(Span::new(0, end));
            let fresh = ScriptCalls::default();
            fresh.restore(broken);
            assert!(fresh.python(source, &api, || None).is_none());
            assert!(fresh.snapshot().is_empty());
        }
    }

    #[test]
    fn the_bound_limits_retention_not_results() {
        let cache = ScriptCalls::default();
        for n in 0..=FILES {
            assert!(cache.python(&n.to_string(), &[], || Some(vec![])).is_some());
        }
        assert_eq!(cache.snapshot().len(), FILES);
        let fresh = ScriptCalls::default();
        fresh.restore(cache.snapshot());
        assert!(fresh.snapshot().is_empty());
        let row = Call {
            api: 0,
            statement: true,
            literal: None,
            binding: None,
        };
        assert_eq!(
            fresh
                .python("x", &["read"], || Some(vec![row; ROWS + 1]))
                .unwrap()
                .len(),
            ROWS + 1
        );
        assert!(fresh.snapshot().is_empty());
    }
}
