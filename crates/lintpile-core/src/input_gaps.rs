//! Required observations for workspace analyses.
use crate::{Inventory, WorkspaceAnalysis};
use camino::{Utf8Path, Utf8PathBuf};
use serde::Serialize;
use std::collections::BTreeSet;

/// A sample, not an inventory. Only the inventory state controls enforcement.
/// Keep the first eight distinct path/code pairs in stable order across packs.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub struct InputGaps(BTreeSet<InputGap>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct InputGap {
    path: Utf8PathBuf,
    code: &'static str,
}

impl InputGaps {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn insert(&mut self, gap: InputGap) {
        self.0.insert(gap);
        if self.0.len() > 8 {
            self.0.pop_last();
        }
    }

    pub fn merge(&mut self, other: Self) {
        for gap in other.0 {
            self.insert(gap);
        }
    }
}

impl WorkspaceAnalysis {
    /// Require a fact only after checking applicability. A missing result
    /// makes this analysis partial without erasing findings. A verified
    /// empty collection is still a successful observation.
    /// Supply the workspace-relative input and a stable versioned reason,
    /// never source text or parser messages.
    pub fn require<T>(
        &mut self,
        path: &Utf8Path,
        code: &'static str,
        observed: Option<T>,
    ) -> Option<T> {
        if observed.is_none() {
            self.inventory = Inventory::Partial;
            if path
                .components()
                .all(|c| matches!(c, camino::Utf8Component::Normal(_)))
            {
                self.input_gaps.insert(InputGap {
                    path: path.as_str().replace(std::path::MAIN_SEPARATOR, "/").into(),
                    code,
                });
            }
        }
        observed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_sample_does_not_decide_coverage() {
        let mut result = WorkspaceAnalysis::default();
        let mut other = WorkspaceAnalysis::default();
        assert_eq!(
            result.require(Utf8Path::new("a"), "test/v1", Some(0)),
            Some(0)
        );
        assert_eq!(result.inventory, Inventory::Complete);
        assert!(result
            .require::<()>(Utf8Path::new("../outside"), "test/v1", None)
            .is_none());
        assert!(result.input_gaps.is_empty());
        assert_eq!(result.inventory, Inventory::Partial);
        for path in ["j", "i", "h", "g", "f", "e", "d", "c", "b", "a", "a"] {
            assert!(other
                .require::<()>(Utf8Path::new(path), "test/v1", None)
                .is_none());
        }
        result.input_gaps.merge(other.input_gaps);
        assert_eq!(
            result
                .input_gaps
                .0
                .iter()
                .map(|gap| gap.path.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "d", "e", "f", "g", "h"]
        );
    }
}
