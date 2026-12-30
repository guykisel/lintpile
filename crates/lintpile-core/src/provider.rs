//! Demand-driven, typed facts for one local analysis. Build an acyclic set of
//! providers from supplied inputs. Share references, not names or global keys.
use std::cell::LazyCell;

use crate::Inventory;

/// A usable fact can still have incomplete coverage. Check the inventory
/// before drawing conclusions from absence.
#[must_use]
pub struct Fact<T> {
    pub value: T,
    pub inventory: Inventory,
}

type Compute<'a, T> = Box<dyn FnOnce() -> Option<Fact<T>> + 'a>;

/// One lazy computation, including its dependency coverage. Construct fresh
/// providers for each evaluation. Not a cross-thread or persistent cache.
/// The erased initializer lets a rule name the input type without naming
/// closures or encoding the whole dependency chain in its signature.
pub struct Provider<'a, T> {
    result: LazyCell<Option<Fact<T>>, Compute<'a, T>>,
}

/// Prerequisites of a single computation. Only requested inputs contribute
/// to its coverage. A computation may add gaps but cannot clear inherited ones.
pub struct Inputs {
    inventory: Inventory,
}

impl<'a, T> Provider<'a, T> {
    /// The first request runs `compute` once. Return `None` when the fact is
    /// unavailable. Return `Some` for verified empty data or usable partial
    /// evidence; call [`Inputs::incomplete`] for gaps detected here.
    /// As with `LazyCell`, a panic poisons the cell. Do not recurse into it.
    pub fn new(compute: impl FnOnce(&mut Inputs) -> Option<T> + 'a) -> Self {
        Self {
            result: LazyCell::new(Box::new(move || {
                let mut inputs = Inputs {
                    inventory: Inventory::Complete,
                };
                Some(Fact {
                    value: compute(&mut inputs)?,
                    inventory: inputs.inventory,
                })
            })),
        }
    }

    pub(crate) fn request(&self, inventory: &mut Inventory) -> Option<&Fact<T>> {
        let fact = LazyCell::force(&self.result).as_ref();
        if fact.is_none_or(|f| f.inventory == Inventory::Partial) {
            *inventory = Inventory::Partial;
        }
        fact
    }
}

impl Inputs {
    /// Require another fact. Use `?` to stop when it is unavailable. A
    /// fallback can retain independent evidence but cannot restore coverage.
    pub fn request<'p, T>(&mut self, provider: &'p Provider<'_, T>) -> Option<&'p Fact<T>> {
        provider.request(&mut self.inventory)
    }

    pub fn incomplete(&mut self) {
        self.inventory = Inventory::Partial;
    }
}
