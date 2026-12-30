//! Narrow reference adapters for already extracted fields. Callers supply
//! the target's external scripts or task registrations, not an arbitrary
//! directory listing. These lookups establish links, not engine validity.

use crate::resolution::{ProviderIndex, Resolution};

/// A nonzero, 32-digit hexadecimal Unity asset ID. Use the same conversion
/// for sidecar declarations and for references. An unreadable required
/// sidecar leaves its provider unexamined, not successfully empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AssetGuid(u128);

pub use AssetGuid as ScriptGuid;

impl AssetGuid {
    #[must_use]
    pub fn parse(hex: &str) -> Option<Self> {
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u128::from_str_radix(hex, 16)
            .ok()
            .filter(|&id| id != 0)
            .map(Self)
    }
}

/// Only the external `MonoScript` form of a Unity `m_Script` reference.
/// Other file IDs, nulls and subassets require different resolution.
pub fn unity_script<'a, P: Ord>(
    scripts: &'a ProviderIndex<ScriptGuid, P>,
    file_id: i64,
    guid: &str,
    asset_type: i32,
) -> Resolution<'a, P> {
    match (file_id, ScriptGuid::parse(guid), asset_type) {
        (11_500_000, Some(id), 3) => scripts.resolve(&id),
        _ => Resolution::Unsupported,
    }
}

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
