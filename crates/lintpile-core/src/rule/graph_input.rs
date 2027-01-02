/// Bytes to materialize for an unchanged graph companion. Selected files
/// always remain complete. The largest request wins across active graphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GraphInput {
    /// Only use bounded prefix reads; snapshot metadata may describe a prefix.
    Prefix(usize),
    /// Complete context for an active graph, not a trigger on its own.
    Companion,
    Complete,
}

impl GraphInput {
    pub fn activates(self) -> bool {
        match self {
            Self::Companion => false,
            Self::Prefix(_) | Self::Complete => true,
        }
    }
}
