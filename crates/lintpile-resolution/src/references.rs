//! Narrow reference adapters for already extracted fields. Callers supply
//! the target's external scripts or task registrations, not an arbitrary
//! directory listing. These lookups establish links, not engine validity.

use crate::resolution::{ProviderIndex, Resolution};

/// Look up a parsed, unqualified XML task under exact-name registration.
/// A namespace can change the meaning even if the local name is identical.
pub fn xml_task<'a, P: Ord>(
    tasks: &'a ProviderIndex<String, P>,
    namespace: Option<&str>,
    local_name: &str,
) -> Resolution<'a, P> {
    if namespace.is_some_and(|ns| !ns.is_empty())
        || local_name.is_empty()
        || local_name.contains(':')
    {
        Resolution::Unsupported
    } else {
        tasks.resolve(local_name)
    }
}
