//! Evidence for one rule in one file. No retained text or syntax nodes.
use crate::FileContext;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Language,
    PathOrOff,
    Target,
    Prefilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Skipped(Skip),
    /// Matches before binding guards. The iterator walk hides failed calls.
    Evaluated {
        matcher_calls: Option<usize>,
        matches: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    /// No file pass for this project-relative path. This does not establish why.
    NotScanned,
    /// No unique decision: e.g. unsupported rule, missing text or no parse.
    Unavailable,
    Skipped(Skip),
    Evaluated {
        matcher_calls: Option<usize>,
        matches: usize,
        /// Diagnostics after rule-local guards, before policy.
        proposed: usize,
        /// Suppressed by inline directives after severity overrides.
        suppressed: usize,
        /// Remaining diagnostics before baseline filtering.
        kept: usize,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Probe {
    id: String,
    decision: OnceLock<Decision>,
}

impl FileContext {
    /// Configure before invoking the file packs.
    pub fn watch_rule(&mut self, id: &str) {
        self.probe = Some(Box::new(Probe {
            id: id.to_owned(),
            decision: OnceLock::new(),
        }));
    }

    pub fn watched_rule(&self) -> Option<&str> {
        self.probe.as_ref().map(|probe| probe.id.as_str())
    }

    /// Record the observed rule's decision, never a prediction from another scan.
    pub fn record_decision(&self, id: &str, decision: Decision) {
        if let Some(probe) = &self.probe
            && probe.id == id
        {
            let _ = probe.decision.set(decision);
        }
    }

    pub fn rule_decision(&self) -> Option<Decision> {
        self.probe.as_ref()?.decision.get().copied()
    }
}
