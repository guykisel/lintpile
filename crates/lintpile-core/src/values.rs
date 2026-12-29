//! Value propagation on a single known evaluation path. The adapter resolves
//! binding identities, write order, call targets and argument conventions.
//! Neither equal spellings nor equal values imply shared storage.

use std::collections::BTreeMap;

/// One frame. Use distinct keys for shadowed declarations. Store immutable
/// facts in `V`, including any source evidence consumers will need.
///
/// ```
/// use lintpile_core::values::Values;
/// let mut values = Values::new();
/// values.set("mode", ("debug", 12));
/// values.copy_from("saved", &"mode");
/// values.alias("ref", "mode");
/// values.set("ref", ("release", 38));
/// assert_eq!(values.get(&"mode"), Some(&("release", 38)));
/// assert_eq!(values.get(&"saved"), Some(&("debug", 12)));
/// ```
#[derive(Clone)]
pub struct Values<K, V> {
    // A slot outlives a name redirected to another slot. Flatten aliases at
    // binding time, so a later rebind cannot retarget earlier references.
    slots: BTreeMap<K, usize>,
    facts: Vec<Option<V>>,
}

impl<K, V> Default for Values<K, V> {
    fn default() -> Self {
        Self {
            slots: BTreeMap::new(),
            facts: Vec::new(),
        }
    }
}

impl<K: Ord, V> Values<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(&mut self, key: K) -> usize {
        *self.slots.entry(key).or_insert_with(|| {
            let index = self.facts.len();
            self.facts.push(None);
            index
        })
    }

    /// `None` means unproven. Never substitute a previous or neighboring value.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.facts[*self.slots.get(key)?].as_ref()
    }

    /// Write through the current storage binding.
    pub fn set(&mut self, key: K, fact: V) {
        let slot = self.slot(key);
        self.facts[slot] = Some(fact);
    }

    /// Assign the current value, not the storage. An unknown source is still a write.
    pub fn copy_from(&mut self, destination: K, source: &K)
    where
        V: Clone,
    {
        let fact = self.get(source).cloned();
        let slot = self.slot(destination);
        self.facts[slot] = fact;
    }

    /// Bind a reference to the source's current storage, even before its first
    /// known write. This is not Python name assignment or a deep object model.
    pub fn alias(&mut self, reference: K, source: K) {
        let slot = self.slot(source);
        self.slots.insert(reference, slot);
    }

    /// An unknown write to known storage invalidates every alias of that storage.
    /// If even the affected storage is unknown, discard the affected frame.
    pub fn invalidate(&mut self, key: &K) {
        if let Some(&slot) = self.slots.get(key) {
            self.facts[slot] = None;
        }
    }
}

/// A symbolic parameter. Its position is meaningful only within this helper.
#[derive(Clone)]
pub struct Parameter<P> {
    index: usize,
    arity: usize,
    declaration: P,
}

impl<K: Ord, P> Values<K, Parameter<P>> {
    /// Start a fresh frame for a proven fixed positional signature. Reject
    /// repeated identities instead of silently keeping the last position.
    pub fn parameters(formals: impl IntoIterator<Item = (K, P)>) -> Option<Self> {
        let formals: Vec<_> = formals.into_iter().collect();
        let arity = formals.len();
        let mut frame = Self::new();
        for (index, (key, declaration)) in formals.into_iter().enumerate() {
            if frame.get(&key).is_some() {
                return None;
            }
            frame.set(
                key,
                Parameter {
                    index,
                    arity,
                    declaration,
                },
            );
        }
        Some(frame)
    }

    /// Summarize the value passed at one known use, after applying the helper's
    /// assignments. Invalidate transformed or possibly overwritten parameters.
    pub fn forwarding(&self, key: &K, use_site: P) -> Option<Forwarding<P>>
    where
        P: Clone,
    {
        Some(Forwarding {
            parameter: self.get(key)?.clone(),
            use_site,
        })
    }
}

/// A positional projection, not a claim that the function runs or has no effects.
/// Rebuild on any binding or body change. Do not pass raw keyword, default or
/// spread arguments: reject them or prove their ordered mapping first.
pub struct Forwarding<P> {
    parameter: Parameter<P>,
    use_site: P,
}

impl<P> Forwarding<P> {
    pub fn index(&self) -> usize {
        self.parameter.index
    }
    pub fn declaration(&self) -> &P {
        &self.parameter.declaration
    }
    pub fn use_site(&self) -> &P {
        &self.use_site
    }

    /// Select exactly the proven slot. `A` can include the caller's own spans.
    pub fn select<'a, A>(&self, actuals: &'a [A]) -> Option<&'a A> {
        if actuals.len() != self.parameter.arity {
            return None;
        }
        actuals.get(self.index())
    }
}
