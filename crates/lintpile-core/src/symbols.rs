//! Resolve a visible name through explicit cross-namespace aliases. The adapter
//! supplies visibility at the use site and authoritative import targets, not a
//! list of files to search by spelling. No module loading or runtime dispatch.
use std::collections::{BTreeMap, BTreeSet};

use crate::{Inventory, Location};

/// Check a single ASCII identifier, optionally admitting dollar signs.
pub fn is_ascii_identifier(s: &str, allow_dollar: bool) -> bool {
    !s.is_empty()
        && s.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphabetic()
                || b == b'_'
                || (allow_dollar && b == b'$')
                || (i > 0 && b.is_ascii_digit())
        })
}

/// One introduction of a name. Include the namespace kind (e.g. type vs value)
/// in the key if the language distinguishes it. `D` is a declaration identity,
/// not the text of a use or the current value stored in the binding.
pub enum Binding<S, N, D> {
    Declaration(D),
    Import { scope: S, name: N },
}

type Entries<S, N, D> = Vec<(Binding<S, N, D>, Location)>;

/// One visibility layer. Each name must have a single introduction to resolve.
/// Preserve duplicates rather than choosing a winner by insertion order.
pub struct Scope<S, N, D> {
    inventory: Inventory,
    names: BTreeMap<N, Entries<S, N, D>>,
}

impl<S, N: Ord, D> Scope<S, N, D> {
    pub fn new(
        inventory: Inventory,
        entries: impl IntoIterator<Item = (N, Binding<S, N, D>, Location)>,
    ) -> Self {
        let mut names = BTreeMap::<_, Vec<_>>::new();
        for (name, binding, site) in entries {
            names.entry(name).or_default().push((binding, site));
        }
        Self { inventory, names }
    }
}

#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Resolution<'a, D> {
    Found {
        declaration: &'a D,
        site: &'a Location,
    },
    /// All relevant scopes were inspected and the selected name was absent.
    Missing,
    /// More than one introduction in the same visibility layer.
    Conflict(Vec<&'a Location>),
    Cycle,
    /// Missing or partial scope, or no supplied lookup context.
    Unknown,
}

/// `imports` is ordered from the use toward the declaration, also on failure.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Lookup<'a, D> {
    pub imports: Vec<&'a Location>,
    pub resolution: Resolution<'a, D>,
}

/// Supply the complete lexical search order, innermost first. A binding stops
/// fallback even if its import cannot be resolved. Imported names use only the
/// selected export scope, never the caller's enclosing scopes.
///
/// ```
/// use std::collections::BTreeMap;
/// use lintpile_core::{Inventory, Location, symbols::{resolve, Binding::*, Scope, Resolution}};
/// let scopes = BTreeMap::from([
///     ("level", Scope::new(Inventory::Complete, [
///         ("open", Import {scope:"engine", name:"load"}, Location::file("level.py")),
///     ])),
///     ("engine", Scope::new(Inventory::Complete, [
///         ("load", Declaration(42), Location::file("engine.py")),
///     ])),
/// ]);
/// let result = resolve(&scopes, &["level"], &"open");
/// assert!(matches!(result.resolution, Resolution::Found { declaration: 42, .. }));
/// ```
pub fn resolve<'a, S: Ord, N: Ord, D>(
    scopes: &'a BTreeMap<S, Scope<S, N, D>>,
    order: &[S],
    name: &N,
) -> Lookup<'a, D> {
    let mut imports = Vec::new();
    let mut outer = order.iter();
    let mut current = outer.next();
    let mut key = name;
    let mut seen = BTreeSet::new();
    let resolution = loop {
        let Some(scope) = current.and_then(|s| scopes.get(s)) else {
            break Resolution::Unknown;
        };
        if scope.inventory == Inventory::Partial {
            break Resolution::Unknown;
        }
        let Some(entries) = scope.names.get(key) else {
            if imports.is_empty()
                && let Some(next) = outer.next()
            {
                current = Some(next);
                continue;
            }
            break Resolution::Missing;
        };
        let [(binding, site)] = entries.as_slice() else {
            break Resolution::Conflict(entries.iter().map(|(_, site)| site).collect());
        };
        match binding {
            Binding::Declaration(declaration) => break Resolution::Found { declaration, site },
            Binding::Import { scope, name } => {
                if !seen.insert((current, key)) {
                    break Resolution::Cycle;
                }
                imports.push(site);
                current = Some(scope);
                key = name;
            }
        }
    };
    Lookup {
        imports,
        resolution,
    }
}
