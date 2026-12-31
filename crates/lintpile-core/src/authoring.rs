//! Individual native rules. A pack owns scheduling and can feed several rules
//! the same borrowed input without registering a linter or parser per rule.
use std::borrow::Borrow;

use crate::{
    coverage::Coverage, targets_satisfy, Diagnostic, Fix, Hint, Inventory, LintpileConfig,
    Location, RelatedLocation, RuleMetadata, Severity, WorkspaceAnalysis,
};

/// One catalog entry and its decision over a file, workspace or pack-defined fact.
/// Construct once per pack. The callback can borrow configuration from its context.
///
/// ```
/// use lintpile_core::{Location, Rule, RuleMetadata, Severity, LintpileConfig, WorkspaceAnalysis};
/// let rule = Rule::new(
///     RuleMetadata::new("game", "game/no-spawn", "Spawn", "Require a spawn", Severity::Error),
///     |spawns: &[Location], out| {
///         if spawns.is_empty() {
///             out.report(Location::file("level"), "Add a spawn");
///         }
///     },
/// );
/// let mut result = WorkspaceAnalysis::default();
/// rule.evaluate(&LintpileConfig::default(), || Some(Vec::<Location>::new()), &mut result);
/// assert_eq!(result.diagnostics[0].rule_id, "game/no-spawn");
/// ```
pub struct Rule<I: ?Sized> {
    metadata: RuleMetadata,
    check: fn(&I, &mut RuleContext<'_>),
}

impl RuleMetadata {
    /// Start with the standard classification and no fix or target requirements.
    /// Set optional fields before passing the declaration to `Rule::new`.
    pub fn new(
        linter: &str,
        id: &str,
        name: &str,
        description: &str,
        default_severity: Severity,
    ) -> Self {
        Self {
            id: id.into(),
            linter: linter.into(),
            name: name.into(),
            description: description.into(),
            default_severity,
            category: crate::RuleCategory::default(),
            confidence: crate::Confidence::default(),
            fixable: false,
            tags: Vec::new(),
            requires: std::collections::BTreeMap::new(),
            maturity: crate::RuleMaturity::Unassessed,
            docs_url: None,
        }
    }
}

impl<I: ?Sized> Rule<I> {
    pub fn new(metadata: RuleMetadata, check: fn(&I, &mut RuleContext<'_>)) -> Self {
        Self { metadata, check }
    }

    pub fn metadata(&self) -> &RuleMetadata {
        &self.metadata
    }

    /// Use the same gate when declaring required inputs for this pass.
    /// Path eligibility and shared input acquisition belong to the pack.
    pub fn enabled(&self, config: &LintpileConfig) -> bool {
        let meta = &self.metadata;
        config
            .effective_severity(&meta.id, meta.default_severity)
            .is_some()
            && targets_satisfy(&config.targets, &meta.requires)
    }

    /// Call only for applicable inputs. A disabled rule never requests evidence.
    /// `None` means required evidence is unavailable, not an empty inventory.
    /// A shared output accumulates diagnostics and never loses partial coverage.
    pub fn evaluate<B: Borrow<I>>(
        &self,
        config: &LintpileConfig,
        input: impl FnOnce() -> Option<B>,
        output: &mut WorkspaceAnalysis,
    ) {
        Self::evaluate_all(std::slice::from_ref(self), config, input, output);
    }

    /// Produce one owned or borrowed input only if at least one rule needs it.
    /// Each enabled rule sees the same value, in declaration order. The value
    /// lives only for this call, not in the rule or a cross-scan cache.
    pub fn evaluate_all<B: Borrow<I>>(
        rules: &[Self],
        config: &LintpileConfig,
        input: impl FnOnce() -> Option<B>,
        output: &mut WorkspaceAnalysis,
    ) {
        let mut enabled = rules.iter().filter(|rule| rule.enabled(config)).peekable();
        if enabled.peek().is_none() {
            return;
        }
        let Some(value) = input() else {
            output.inventory = Inventory::Partial;
            return;
        };
        for rule in enabled {
            (rule.check)(
                value.borrow(),
                &mut RuleContext {
                    metadata: &rule.metadata,
                    config,
                    output,
                },
            );
        }
    }
}

/// Only the declaration supplies the identity of findings from this callback.
pub struct RuleContext<'a> {
    metadata: &'a RuleMetadata,
    pub config: &'a LintpileConfig,
    output: &'a mut WorkspaceAnalysis,
}

impl RuleContext<'_> {
    /// Keep proven findings even when some facts are missing.
    pub fn incomplete(&mut self) {
        self.output.inventory = Inventory::Partial;
    }

    /// Request a shared fact. Missing or partial evidence marks this workspace
    /// analysis partial, including when a previous rule populated the provider.
    pub fn request<'p, T>(
        &mut self,
        provider: &'p crate::provider::Provider<'_, T>,
    ) -> Option<&'p crate::provider::Fact<T>> {
        provider.request(&mut self.output.inventory)
    }

    /// Take a final match witness. Only an undecided outcome makes the
    /// inventory partial; a proven non-match leaves coverage unchanged.
    pub fn matched<H, M>(&mut self, decision: Coverage<H, M>) -> Option<H> {
        match decision {
            Coverage::Covered(hit) => Some(hit),
            Coverage::Missing(_) => None,
            Coverage::Unknown => {
                self.incomplete();
                None
            }
        }
    }

    /// Emit immediately. The engine still applies severity overrides and suppressions.
    pub fn report(&mut self, location: Location, message: impl Into<String>) -> Finding<'_> {
        let meta = self.metadata;
        let diagnostic = Diagnostic::new(
            &meta.id,
            &meta.linter,
            meta.default_severity,
            message,
            location,
        )
        .with_category(meta.category)
        .with_confidence(meta.confidence);
        Finding {
            diagnostic: self.output.diagnostics.push_mut(diagnostic),
            fixable: meta.fixable,
        }
    }
}

/// Enrich a reported occurrence without changing its rule identity or fingerprint inputs.
pub struct Finding<'a> {
    diagnostic: &'a mut Diagnostic,
    fixable: bool,
}

impl Finding<'_> {
    pub fn related(&mut self, location: Location, message: impl Into<String>) -> &mut Self {
        self.diagnostic.related.push(RelatedLocation {
            location,
            message: message.into(),
        });
        self
    }

    pub fn hint(&mut self, hint: Hint) -> &mut Self {
        self.diagnostic.hint = Some(hint);
        self
    }

    pub fn severity(&mut self, severity: Severity) -> &mut Self {
        self.diagnostic.severity = severity;
        self
    }

    /// Attach a proposed edit only for a rule declared fixable. The engine validates
    /// edits and controls writes. Return the original proposal on refusal.
    pub fn fix(&mut self, fix: Fix) -> Result<(), Fix> {
        if !self.fixable {
            return Err(fix);
        }
        self.diagnostic.fix = Some(fix);
        Ok(())
    }
}
