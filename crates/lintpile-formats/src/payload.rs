//! Bind identities to exact approved names, not to a bag of hashes. The caller
//! validates paths and supplies complete inventories for one immutable handoff.
use std::collections::BTreeMap;

/// SHA-256 of a complete byte stream and its actual length, not a prefix.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Identity<'a> {
    size: u64,
    digest: &'a str,
}

impl<'a> Identity<'a> {
    pub fn new(size: u64, digest: &'a str) -> Option<Self> {
        crate::valid_sha256(digest).then_some(Self { size, digest })
    }

    /// Only for delivery contracts that preserve the original payload bytes.
    pub fn from_pointer(bytes: &'a [u8]) -> Result<Self, crate::Gap> {
        let pointer = crate::basic_lfs_pointer(Some(bytes), Some(bytes.len() as u64))?;
        Ok(Self {
            size: pointer.size,
            digest: pointer.sha256,
        })
    }
}

#[derive(Clone, Copy)]
pub enum Requirement {
    Required,
    Optional,
}

/// An omitted path means proven absence. Keep failed reads explicit.
#[derive(Clone, Copy)]
pub enum Observation<'a> {
    Complete(Identity<'a>),
    BudgetExceeded,
    Unavailable,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Verified,
    OmittedOptional,
    MissingRequired,
    Unexpected,
    UnknownReference,
    BudgetExceeded,
    Unavailable,
    WrongSize,
    WrongDigest,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Scope<'a> {
    pub target: &'a str,
    pub revision: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Invalid {
    Scope,
    NoRequiredPaths,
    Duplicate,
    UnapprovedReference,
}

/// Check each binding separately even when several paths share one identity.
/// Reject duplicate input rows before they can overwrite each other.
pub fn compare<'a>(
    selected: Scope<'_>,
    recorded: Scope<'_>,
    policy: impl IntoIterator<Item = (&'a str, Requirement)>,
    references: impl IntoIterator<Item = (&'a str, Identity<'a>)>,
    actual: impl IntoIterator<Item = (&'a str, Observation<'a>)>,
) -> Result<BTreeMap<&'a str, Outcome>, Invalid> {
    if selected != recorded
        || selected.target.trim().is_empty()
        || selected.revision.trim().is_empty()
    {
        return Err(Invalid::Scope);
    }
    let mut outcomes = BTreeMap::new();
    for (path, requirement) in policy {
        let absent = match requirement {
            Requirement::Required => Outcome::MissingRequired,
            Requirement::Optional => Outcome::OmittedOptional,
        };
        if outcomes.insert(path, absent).is_some() {
            return Err(Invalid::Duplicate);
        }
    }
    if !outcomes.values().any(|v| *v == Outcome::MissingRequired) {
        return Err(Invalid::NoRequiredPaths);
    }
    let mut expected = BTreeMap::new();
    for (path, identity) in references {
        if !outcomes.contains_key(path) {
            return Err(Invalid::UnapprovedReference);
        }
        if expected.insert(path, identity).is_some() {
            return Err(Invalid::Duplicate);
        }
    }
    for (path, observed) in actual {
        let outcome = match outcomes.get(path) {
            None => Outcome::Unexpected,
            Some(Outcome::MissingRequired | Outcome::OmittedOptional) => match observed {
                Observation::BudgetExceeded => Outcome::BudgetExceeded,
                Observation::Unavailable => Outcome::Unavailable,
                Observation::Complete(found) => match expected.get(path) {
                    None => Outcome::UnknownReference,
                    Some(want) if want.size != found.size => Outcome::WrongSize,
                    Some(want) if want.digest != found.digest => Outcome::WrongDigest,
                    Some(_) => Outcome::Verified,
                },
            },
            Some(_) => return Err(Invalid::Duplicate),
        };
        outcomes.insert(path, outcome);
    }
    Ok(outcomes)
}
