//! Apply ordered, resolved helper summaries on one supplied path. Effects
//! on the same storage interact even when written through different formals.
//! No source dispatch, scheduling, path search or execution of analyzed code.

use std::collections::BTreeMap;

use crate::{values::Values, Inventory};

/// How a parameter accesses the modeled storage, not a language keyword.
/// A copied handle can still share the object it selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passing {
    Shared,
    Snapshot,
}

/// One supported path through a resolved function. `F` identifies functions,
/// `K` identifies bindings within a frame, `C` a cache slot and `P` a site.
/// Rebuild for changed bodies, dispatch, contracts or path choices. Missing
/// effects, possible escapes or unmodeled writes require a partial inventory.
pub struct Summary<F, K, C, P> {
    pub parameters: Vec<(K, Passing)>,
    pub body: Vec<(Step<F, K, C>, P)>,
    /// A by-value return, not a reference to a callee local.
    pub returns: Option<K>,
    pub inventory: Inventory,
}

/// Use distinct binding IDs even for same-spelled declarations. `Read`,
/// `Save` and captured call results introduce fresh locals. `Assign` and
/// `Write` replace the entire modeled value, not a field or an additive merge.
pub enum Step<F, K, C> {
    /// An external observation. A cached result denotes a use of the slot,
    /// NOT proof this invocation initialized it or earned a dependency.
    Read {
        receiver: K,
        cache: Option<C>,
        into: K,
    },
    Save {
        from: K,
        into: K,
    },
    Assign {
        from: K,
        to: K,
    },
    /// An independent replacement, unrelated to the old value.
    Write {
        to: K,
    },
    Call {
        function: F,
        arguments: Vec<K>,
        into: Option<K>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Storage<K> {
    Caller(K),
    Local { invocation: usize, binding: K },
}

/// Where a value came from, before any whole-value transfers. An event index
/// belongs to this trace alone. A cached read still needs a cache history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin<K> {
    Entry(K),
    Event(usize),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect<K, C> {
    Read {
        receiver: Storage<K>,
        /// Value at this use, not necessarily the one that warmed the cache.
        receiver_origin: Origin<K>,
        cache: Option<C>,
    },
    Write,
    Transfer {
        from: Storage<K>,
    },
}

/// An explicit effect, including private and subsequently overwritten writes.
#[derive(Debug, PartialEq, Eq)]
pub struct Event<K, C, P> {
    pub calls: Vec<P>,
    pub site: P,
    pub effect: Effect<K, C>,
    pub destination: Storage<K>,
    pub origin: Origin<K>,
}

pub struct Trace<K, C, P> {
    events: Vec<Event<K, C, P>>,
    values: Values<Storage<K>, Origin<K>>,
    returned: Option<Origin<K>>,
}

impl<K: Clone + Ord, C, P> Trace<K, C, P> {
    /// In supplied evaluation order. Parameter passing and by-value returns
    /// preserve origins without inventing extra read or write sites.
    pub fn events(&self) -> &[Event<K, C, P>] {
        &self.events
    }

    /// The surviving value, not just the last attempted mutation. `None`
    /// means the key was not an actual argument to the entry point.
    pub fn output(&self, key: &K) -> Option<&Origin<K>> {
        self.values.get(&Storage::Caller(key.clone()))
    }

    pub fn returned(&self) -> Option<&Origin<K>> {
        self.returned.as_ref()
    }
}

/// Reject the entire application. Never treat a successful prefix as a
/// complete summary. Deeper or recursive calls require a different model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    MissingFunction,
    Partial,
    Arity,
    Binding,
    MissingReturn,
    Recursion,
    Limit,
}

/// Apply with concrete caller storage identities. Repeat an actual to express
/// aliasing. Bound expansion by `budget` (one unit per invocation, formal and
/// step) and 32 nested frames, including the entry. No persistent cache.
///
/// ```
/// use std::collections::BTreeMap;
/// use lintpile_core::{Inventory, effects::{apply, Origin, Passing, Step, Summary}};
/// let draw: Summary<_,_,(),_> = Summary {
///     parameters: vec![("tint", Passing::Snapshot)],
///     body: vec![(Step::Write { to: "tint" }, 10)],
///     returns: Some("tint"), inventory: Inventory::Complete,
/// };
/// let trace = apply(&BTreeMap::from([("draw", draw)]), &"draw", &["scene"], 10).unwrap();
/// assert_eq!(trace.output(&"scene"), Some(&Origin::Entry("scene")));
/// assert_eq!(trace.returned(), Some(&Origin::Event(0)));
/// ```
pub fn apply<F: Ord, K: Ord + Clone, C: Clone, P: Clone>(
    functions: &BTreeMap<F, Summary<F, K, C, P>>,
    entry: &F,
    actuals: &[K],
    budget: usize,
) -> Result<Trace<K, C, P>, Unknown> {
    if actuals.len() > budget {
        return Err(Unknown::Limit);
    }
    let mut run = Run {
        functions,
        trace: Trace {
            events: Vec::new(),
            values: Values::new(),
            returned: None,
        },
        stack: Vec::new(),
        calls: Vec::new(),
        remaining: budget,
        invocations: 0,
    };
    let mut arguments = Vec::new();
    for key in actuals {
        let place = Storage::Caller(key.clone());
        run.trace
            .values
            .set(place.clone(), Origin::Entry(key.clone()));
        arguments.push(place);
    }
    run.trace.returned = run.invoke(entry, arguments)?;
    Ok(run.trace)
}

// Cap both native recursion and the evidence copied to each event.
const MAX_FRAMES: usize = 32;

struct Run<'a, F, K, C, P> {
    functions: &'a BTreeMap<F, Summary<F, K, C, P>>,
    trace: Trace<K, C, P>,
    stack: Vec<&'a F>,
    calls: Vec<P>,
    remaining: usize,
    invocations: usize,
}

struct Frame<K> {
    id: usize,
    bindings: BTreeMap<K, Storage<K>>,
}

impl<K: Ord + Clone> Frame<K> {
    fn resolve(&self, key: &K) -> Result<Storage<K>, Unknown> {
        self.bindings.get(key).cloned().ok_or(Unknown::Binding)
    }

    fn bind(&mut self, key: &K, storage: Storage<K>) -> Result<(), Unknown> {
        if self.bindings.insert(key.clone(), storage).is_some() {
            return Err(Unknown::Binding);
        }
        Ok(())
    }

    fn local(&mut self, key: &K) -> Result<Storage<K>, Unknown> {
        let storage = Storage::Local {
            invocation: self.id,
            binding: key.clone(),
        };
        self.bind(key, storage.clone())?;
        Ok(storage)
    }
}

impl<'a, F: Ord, K: Ord + Clone, C: Clone, P: Clone> Run<'a, F, K, C, P> {
    fn invoke(
        &mut self,
        function: &'a F,
        actuals: Vec<Storage<K>>,
    ) -> Result<Option<Origin<K>>, Unknown> {
        if self.stack.contains(&function) {
            return Err(Unknown::Recursion);
        }
        if self.stack.len() >= MAX_FRAMES {
            return Err(Unknown::Limit);
        }
        let body = self
            .functions
            .get(function)
            .ok_or(Unknown::MissingFunction)?;
        if body.inventory == Inventory::Partial {
            return Err(Unknown::Partial);
        }
        if body.parameters.len() != actuals.len() {
            return Err(Unknown::Arity);
        }
        let cost = 1 + actuals.len() + body.body.len();
        self.remaining = self.remaining.checked_sub(cost).ok_or(Unknown::Limit)?;
        self.stack.push(function);
        let mut frame = Frame {
            id: self.invocations,
            bindings: BTreeMap::new(),
        };
        self.invocations += 1;
        for ((key, mode), source) in body.parameters.iter().zip(actuals) {
            match mode {
                Passing::Shared => frame.bind(key, source)?,
                Passing::Snapshot => self.trace.values.copy_from(frame.local(key)?, &source),
            }
        }
        for (step, site) in &body.body {
            self.step(&mut frame, step, site)?;
        }
        self.stack.pop();
        body.returns
            .as_ref()
            .map(|key| self.origin(&frame.resolve(key)?))
            .transpose()
    }

    fn origin(&self, storage: &Storage<K>) -> Result<Origin<K>, Unknown> {
        self.trace
            .values
            .get(storage)
            .cloned()
            .ok_or(Unknown::Binding)
    }

    fn step(
        &mut self,
        frame: &mut Frame<K>,
        step: &'a Step<F, K, C>,
        site: &P,
    ) -> Result<(), Unknown> {
        let (effect, destination) = match step {
            Step::Read {
                receiver,
                cache,
                into,
            } => {
                let receiver = frame.resolve(receiver)?;
                let receiver_origin = self.origin(&receiver)?;
                (
                    Effect::Read {
                        receiver,
                        receiver_origin,
                        cache: cache.clone(),
                    },
                    frame.local(into)?,
                )
            }
            Step::Save { from, into } => (
                Effect::Transfer {
                    from: frame.resolve(from)?,
                },
                frame.local(into)?,
            ),
            Step::Assign { from, to } => (
                Effect::Transfer {
                    from: frame.resolve(from)?,
                },
                frame.resolve(to)?,
            ),
            Step::Write { to } => (Effect::Write, frame.resolve(to)?),
            Step::Call {
                function,
                arguments,
                into,
            } => {
                if arguments.len() > self.remaining {
                    return Err(Unknown::Limit);
                }
                let actuals = arguments
                    .iter()
                    .map(|arg| frame.resolve(arg))
                    .collect::<Result<_, _>>()?;
                self.calls.push(site.clone());
                let result = self.invoke(function, actuals)?;
                self.calls.pop();
                if let Some(key) = into {
                    self.trace
                        .values
                        .set(frame.local(key)?, result.ok_or(Unknown::MissingReturn)?);
                }
                return Ok(());
            }
        };
        let origin = match &effect {
            Effect::Transfer { from } => self.origin(from)?,
            Effect::Read { .. } | Effect::Write => Origin::Event(self.trace.events.len()),
        };
        self.trace.values.set(destination.clone(), origin.clone());
        self.trace.events.push(Event {
            calls: self.calls.clone(),
            site: site.clone(),
            effect,
            destination,
            origin,
        });
        Ok(())
    }
}
