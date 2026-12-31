use super::{
    check_dependency_cycles, check_lakos_nccd_budget, check_martin_stability,
    cumulative_dependencies, resolve_dependencies, BoundaryCheck, DomainModules, ModuleGraph,
    ModuleInventory, RULE_FORBIDDEN_DEPENDENCY, RULE_HIGH_COUPLING_NCCD,
    RULE_NO_CIRCULAR_DEPENDENCIES, RULE_UNSTABLE_DEPENDENCY,
};
use lintpile_core::{DependencyBoundary, Inventory, LintpileConfig, Severity, WorkspaceAnalysis};

/// Manifest selection and workspace dispatch must agree on which checks can run.
pub(super) struct DependencyChecks<'a> {
    boundaries: &'a [DependencyBoundary],
    cycles: bool,
    stability: bool,
    max_nccd: Option<f64>,
}

impl<'a> DependencyChecks<'a> {
    pub(super) fn active(config: &'a LintpileConfig) -> Option<Self> {
        let cfg = &config.linters.arch;
        if !cfg.enabled {
            return None;
        }
        let enabled = |id, default| config.effective_severity(id, default).is_some();
        let checks = Self {
            boundaries: if enabled(RULE_FORBIDDEN_DEPENDENCY, Severity::Error) {
                &cfg.boundaries
            } else {
                &[]
            },
            cycles: cfg.check_circular_dependencies
                && enabled(RULE_NO_CIRCULAR_DEPENDENCIES, Severity::Error),
            stability: cfg.check_stable_dependencies
                && enabled(RULE_UNSTABLE_DEPENDENCY, Severity::Warning),
            max_nccd: cfg
                .max_nccd
                .filter(|_| enabled(RULE_HIGH_COUPLING_NCCD, Severity::Warning)),
        };
        (!checks.boundaries.is_empty() || checks.needs_graph()).then_some(checks)
    }

    fn needs_graph(&self) -> bool {
        self.cycles || self.stability || self.max_nccd.is_some()
    }

    pub(super) fn run(&self, inventory: ModuleInventory) -> WorkspaceAnalysis {
        let mut diags = Vec::new();
        let mut count = 0;
        let mut ccd = 0;
        // Names resolve only within their own manifest domain. Reachability
        // adds across disjoint graphs; normalize once for the whole workspace.
        // Only graph checks need unambiguous targets. Direct bans inspect declarations.
        let partial = inventory.partial
            || self.needs_graph()
                && inventory
                    .domains
                    .values()
                    .any(DomainModules::has_collisions);
        let mut checks: Vec<_> = self
            .boundaries
            .iter()
            .filter_map(BoundaryCheck::compile)
            .collect();
        for modules in inventory.domains.into_values() {
            let mut graph = self.needs_graph().then(ModuleGraph::new);
            resolve_dependencies(&modules, &mut checks, graph.as_mut());
            // Preserve declaration order within each boundary, in policy order.
            for check in &mut checks {
                diags.append(&mut check.findings);
            }
            let Some(graph) = graph else {
                continue;
            };
            if self.cycles {
                check_dependency_cycles(&graph, &mut diags);
            }
            // Positive edges still stand, but ratios depend on the missing modules.
            if partial {
                continue;
            }
            if self.max_nccd.is_some() {
                count += graph.node_count();
                ccd += cumulative_dependencies(&graph);
            }
            if self.stability {
                check_martin_stability(&graph, &mut diags);
            }
        }
        if let Some(max_nccd) = self.max_nccd {
            check_lakos_nccd_budget(count, ccd, max_nccd, &mut diags);
        }
        WorkspaceAnalysis {
            diagnostics: diags,
            inventory: if partial {
                Inventory::Partial
            } else {
                Inventory::Complete
            },
            ..WorkspaceAnalysis::default()
        }
    }
}
