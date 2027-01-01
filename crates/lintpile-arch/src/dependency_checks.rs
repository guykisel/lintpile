use super::{
    cargo, check_dependency_cycles, check_lakos_nccd_budget, check_martin_stability,
    cumulative_dependencies, external, ignored_assembly, resolve_dependencies, ArchLinter,
    BoundaryCheck, DomainModules, ModuleGraph, ModuleInventory, RULE_FORBIDDEN_DEPENDENCY,
    RULE_HIGH_COUPLING_NCCD, RULE_NO_CIRCULAR_DEPENDENCIES, RULE_UNSTABLE_DEPENDENCY,
};
use lintpile_core::{
    DependencyBoundary, Inventory, Linter, LintpileConfig, Severity, WorkspaceAnalysis,
    WorkspaceContext,
};

/// Manifest selection and workspace dispatch must agree on which checks can run.
pub(super) struct DependencyChecks<'a> {
    config: &'a LintpileConfig,
    boundaries: &'a [DependencyBoundary],
    external: bool,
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
            config,
            external: enabled(external::RULE, Severity::Warning),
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
        (checks.external || checks.needs_modules()).then_some(checks)
    }

    pub(super) fn accepts(&self, path: &camino::Utf8Path) -> bool {
        self.needs_modules() || (self.external && path.as_str().ends_with(".Build.cs"))
    }

    fn needs_modules(&self) -> bool {
        !self.boundaries.is_empty() || self.needs_graph()
    }

    fn needs_graph(&self) -> bool {
        self.cycles || self.stability || self.max_nccd.is_some()
    }

    /// Polyglot workspace module extractor supporting Rust `Cargo.toml`, Unity `*.asmdef`,
    /// and Unreal `*.Build.cs` & `*.uplugin`.
    pub(super) fn load(&self, ctx: &WorkspaceContext) -> ModuleInventory {
        let config = self.config;
        let mut inventory = ModuleInventory::default();
        if self.needs_modules() {
            cargo::collect(ctx, config, &mut inventory);
        }
        for file in &ctx.files {
            let path = &file.rel_path;
            if path.file_name() == Some("Cargo.toml")
                || !self.accepts(path)
                || !ArchLinter.is_workspace_manifest(path)
                || ignored_assembly(path, config)
            {
                continue;
            }
            let parsed = ctx
                .read_text(file, config)
                .and_then(|text| inventory.parse_module_manifest(path, &text));
            if let Some((domain, name, info)) = parsed {
                inventory
                    .domains
                    .entry(domain)
                    .or_default()
                    .insert(name, path, info);
            } else {
                inventory.partial = true;
            }
        }
        inventory
    }

    pub(super) fn run(&self, ctx: &WorkspaceContext) -> WorkspaceAnalysis {
        let inventory = self.load(ctx);
        let mut diags = if self.external {
            external::check(crate::LINTER_NAME, ctx, inventory.registrations)
        } else {
            Vec::new()
        };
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
