//! Rules over ordered, independently keyed events. The caller supplies a known
//! initial boundary, event order and identity, not just lexical proximity.
//! No parsing, control flow inference or diagnostic policy lives here.

use std::collections::BTreeMap;

/// A transition receives `None` at the initial state. `unfinished` is only
/// consulted for outstanding states at a proven end of the stream.
///
/// ```
/// use lintpile_core::protocol::{Rule, Step};
/// enum Event { Begin, End }
/// let pairs = Rule {
///     transition: |open, event| match (open, event) {
///         (None, Event::Begin) => Step::Enter(()),
///         (Some(()), Event::End) => Step::Complete,
///         (Some(()), Event::Begin) => Step::Reject("already open"),
///         (None, Event::End) => Step::Reject("not open"),
///     },
///     unfinished: |_| Some("missing end"),
/// };
/// let mut trace = pairs.start();
/// assert!(trace.observe("A", Event::Begin, 12).is_none());
/// let hit = trace.observe("A", Event::Begin, 18).unwrap();
/// assert_eq!((hit.reason, hit.at, hit.previous), ("already open", 18, Some(12)));
/// assert!(trace.observe("A", Event::End, 24).is_none());
/// assert_eq!(trace.finish().count(), 0);
/// ```
pub struct Rule<S, E, V> {
    pub transition: fn(Option<&S>, E) -> Step<S, V>,
    pub unfinished: fn(&S) -> Option<V>,
}

/// A rejected event leaves the last accepted state and its evidence intact.
pub enum Step<S, V> {
    /// Record a new state and the event that established it.
    Enter(S),
    /// Return to the initial state and release this key's evidence.
    Complete,
    /// Preserve the current state and evidence without reporting.
    Stay,
    Reject(V),
}

/// P can be a span, a cross-file location or another evidence handle.
#[derive(Debug, PartialEq, Eq)]
pub struct Violation<K, P, V> {
    pub key: K,
    pub reason: V,
    pub at: P,
    pub previous: Option<P>,
}

/// One evaluation. A missing key is initial; an explicit `None` is unknown.
#[must_use = "finish a complete trace or explicitly discard an incomplete one"]
pub struct Trace<'a, K, S, E, P, V> {
    rule: &'a Rule<S, E, V>,
    states: BTreeMap<K, Option<(S, P)>>,
}

impl<S, E, V> Rule<S, E, V> {
    /// Start a fresh scope. Interleave independent keys in observation order.
    pub fn start<K: Ord, P>(&self) -> Trace<'_, K, S, E, P, V> {
        Trace {
            rule: self,
            states: BTreeMap::new(),
        }
    }
}

impl<K: Ord, S, E, P, V> Trace<'_, K, S, E, P, V> {
    /// Ignore further events and end checks for this key after an unknown effect.
    /// If the affected keys are unknown, discard the entire trace instead.
    pub fn invalidate(&mut self, key: K) {
        self.states.insert(key, None);
    }

    /// Resume only at an independently established initial boundary.
    pub fn reset(&mut self, key: &K) {
        self.states.remove(key);
    }

    /// Check one event, cloning prior evidence only on rejection.
    pub fn observe(&mut self, key: K, event: E, at: P) -> Option<Violation<K, P, V>>
    where
        P: Clone,
    {
        let prior = match self.states.get(&key) {
            Some(entry) => Some(entry.as_ref()?),
            None => None,
        };
        match (self.rule.transition)(prior.map(|(state, _)| state), event) {
            Step::Enter(state) => {
                self.states.insert(key, Some((state, at)));
            }
            Step::Complete => self.reset(&key),
            Step::Stay => {}
            Step::Reject(reason) => {
                return Some(Violation {
                    key,
                    reason,
                    at,
                    previous: prior.map(|(_, evidence)| evidence.clone()),
                })
            }
        }
        None
    }

    /// Consume a complete trace. Point each end violation at the event that
    /// established the outstanding state, in deterministic key order.
    pub fn finish(self) -> impl Iterator<Item = Violation<K, P, V>> {
        let unfinished = self.rule.unfinished;
        self.states.into_iter().filter_map(move |(key, entry)| {
            let (state, at) = entry?;
            Some(Violation {
                key,
                reason: unfinished(&state)?,
                at,
                previous: None,
            })
        })
    }
}
