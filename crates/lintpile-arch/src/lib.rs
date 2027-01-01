mod build_cs;
mod build_trial;
mod cargo;
#[cfg(test)]
mod coverage_tests;
mod dependency_checks;
use build_cs::external;
use cargo::default_run;
use dependency_checks::DependencyChecks;
use lintpile_resolution::unity_assemblies::UnityAsmdef;
pub use lintpile_resolution::{references, resolution};
pub mod rust_methods;
mod rust_path;

use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8PathBuf;
use globset::{Glob, GlobSet, GlobSetBuilder};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, ImportMode, Linter, LintpileConfig, Location,
    RuleCategory, RuleMetadata, Severity, SourceSlice, Span, WorkspaceAnalysis, WorkspaceContext,
};
use petgraph::algo::kosaraju_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::{Bfs, EdgeRef, VisitMap, Visitable, Walker};
use serde::Deserialize;

pub const LINTER_NAME: &str = "arch";

pub const RULE_FORBIDDEN_DEPENDENCY: &str = "arch/forbidden-dependency";
pub const RULE_NO_CIRCULAR_DEPENDENCIES: &str = "arch/no-circular-dependencies";
pub const RULE_FORBIDDEN_IMPORT: &str = "arch/forbidden-import";
pub const RULE_HIGH_COUPLING_NCCD: &str = "arch/high-coupling-nccd";
pub const RULE_UNSTABLE_DEPENDENCY: &str = "arch/unstable-dependency";

/// Cross-language repository architecture linter powered by `petgraph`.
///
/// Extracts dependency graphs from:
/// - Rust Cargo workspaces (`Cargo.toml`)
/// - Unreal Engine modules (`*.Build.cs` & `*.uplugin`)
/// - `Unity3D` Assembly Definitions (`*.asmdef`)
///
/// Enforces:
/// - Layer/module dependency boundaries (`arch/forbidden-dependency`)
/// - Acyclic dependency graphs via Kosaraju's SCC (`arch/no-circular-dependencies`)
/// - John Lakos Normalized Cumulative Component Dependency (`arch/high-coupling-nccd`)
/// - Robert C. Martin Stable Dependencies Principle (`arch/unstable-dependency`)
/// - Scoped forbidden API/import invariants (`arch/forbidden-import`)
#[derive(Debug, Default)]
pub struct ArchLinter;

impl ArchLinter {
    pub fn new() -> Self {
        Self
    }
}

fn arch_meta(
    id: &str,
    name: &str,
    description: &str,
    default_severity: Severity,
    confidence: Confidence,
    tags: &[&str],
) -> RuleMetadata {
    RuleMetadata {
        id: id.to_string(),
        linter: LINTER_NAME.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        default_severity,
        category: RuleCategory::Architecture,
        confidence,
        fixable: false,
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        requires: BTreeMap::new(),
        maturity: lintpile_core::RuleMaturity::Unassessed,
        docs_url: None,
    }
}

impl Linter for ArchLinter {
    fn expects_source(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        self.needs_workspace_manifest(path, config)
            || (config.linters.arch.enabled
                && (active_trial(path, config)
                    || default_run::active(path, config)
                    || matching_imports(path, config).next().is_some()))
    }

    fn name(&self) -> &str {
        LINTER_NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![
            default_run::metadata(),
            arch_meta(
                external::RULE,
                "Directory registered as an Unreal build dependency file",
                "Checks ModuleRules external dependencies against directories witnessed by files in the scan.",
                Severity::Warning,
                Confidence::Medium,
                &["unreal", "build", "dependencies"],
            ),
            arch_meta(
                build_trial::INVALID,
                "Valid build reuse trial",
                "Rejects incomplete or inconsistent evidence in `*.lintpile-build-trial.json`.",
                Severity::Error,
                Confidence::High,
                &["build", "evidence"],
            ),
            arch_meta(
                build_trial::STALE,
                "Stale build output after a source, tool or profile change",
                "Compares a cache hit, skipped action or consumed generator output retained across invocations with two clean builds.",
                Severity::Error,
                Confidence::High,
                &["build", "dependencies", "cache"],
            ),
            arch_meta(
                RULE_FORBIDDEN_DEPENDENCY,
                "Enforce module/crate dependency boundaries",
                "Flags disallowed dependencies between architectural layers, Rust crates, Unreal modules (`.Build.cs`/`.uplugin`), or Unity assemblies (`.asmdef`).",
                Severity::Error,
                Confidence::High,
                &["architecture", "dependencies", "boundaries"],
            ),
            arch_meta(
                RULE_NO_CIRCULAR_DEPENDENCIES,
                "Forbid circular module/crate dependencies",
                "Detects dependency cycles across workspace crates/modules/assemblies using Kosaraju's SCC algorithm.",
                Severity::Error,
                Confidence::High,
                &["architecture", "dependencies", "graph"],
            ),
            arch_meta(
                RULE_FORBIDDEN_IMPORT,
                "Forbid disallowed API or module imports in scoped paths",
                "Enforces path-scoped API boundaries configured in `[[linters.arch.forbidden_imports]]` (e.g. keeping rule crates pure without direct `std::fs`).",
                Severity::Error,
                Confidence::High,
                &["architecture", "boundaries", "multi-language"],
            ),
            arch_meta(
                RULE_HIGH_COUPLING_NCCD,
                "Lakos Normalized Cumulative Component Dependency (NCCD) budget",
                "Measures physical module coupling via John Lakos's CCD/NCCD metric to catch build-time and dependency explosions early.",
                Severity::Warning,
                Confidence::Medium,
                &["architecture", "metrics", "build-time", "lakos"],
            ),
            arch_meta(
                RULE_UNSTABLE_DEPENDENCY,
                "Stable Dependencies Principle (Robert C. Martin Instability)",
                "Warns when a stable foundation module (low Instability I) depends on a volatile leaf module (high Instability I).",
                Severity::Warning,
                Confidence::Medium,
                &["architecture", "metrics", "coupling", "martin"],
            ),
        ]
    }

    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        let cfg = &config.linters.arch;
        if !cfg.enabled || ctx.is_binary {
            return Vec::new();
        }
        let Some(text) = ctx.text() else {
            return Vec::new();
        };

        let mut diags = Vec::new();
        if default_run::active(&ctx.rel_path, config) {
            diags.extend(default_run::check(ctx, text));
        }
        if active_trial(&ctx.rel_path, config) {
            diags.extend(build_trial::check(ctx, text));
        }
        // rule-source: arch/forbidden-import imports
        let (literal, paths): (Vec<_>, Vec<_>) =
            matching_imports(&ctx.rel_path, config).partition(|r| r.mode == ImportMode::Literal);
        if !paths.is_empty() {
            rust_path::check(ctx, text, &paths, &mut diags);
        }
        if literal.is_empty() {
            return diags;
        }
        // lintpile-ignore-next-line[project/physical-line-syntax]: Literal mode explicitly matches once per non-comment line.
        for source in SourceSlice::new(text).lines() {
            if !is_comment_line(source.text()) {
                scan_line_forbidden_imports(ctx, source, &literal, &mut diags);
            }
        }
        diags
    }

    fn needs_workspace_target(
        &self,
        ctx: &WorkspaceContext,
        target: &str,
        config: &LintpileConfig,
    ) -> bool {
        target.eq_ignore_ascii_case("unity")
            && DependencyChecks::active(config).is_some_and(|checks| {
                ctx.files.iter().any(|file| {
                    unity_exclusion_candidate(&file.rel_path) && checks.accepts(&file.rel_path)
                })
            })
    }

    fn needs_workspace_manifest(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        self.is_workspace_manifest(path)
            && !ignored_assembly(path, config)
            && DependencyChecks::active(config).is_some_and(|checks| checks.accepts(path))
    }

    fn is_workspace_manifest(&self, path: &camino::Utf8Path) -> bool {
        path.file_name().is_some_and(|name| {
            name == "Cargo.toml"
                || name.ends_with(".asmdef")
                || name.ends_with(".Build.cs")
                || name.ends_with(".uplugin")
        })
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        self.analyze_workspace(ctx, config).diagnostics
    }

    fn analyze_workspace(
        &self,
        ctx: &WorkspaceContext,
        config: &LintpileConfig,
    ) -> WorkspaceAnalysis {
        let Some(checks) = DependencyChecks::active(config) else {
            return WorkspaceAnalysis::default();
        };
        checks.run(ctx)
    }
}

fn is_comment_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("--")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
}

fn scan_line_forbidden_imports(
    ctx: &FileContext,
    line: SourceSlice<'_>,
    rules: &[&lintpile_core::ForbiddenImportRule],
    diags: &mut Vec<Diagnostic>,
) {
    for rule in rules {
        for pat in &rule.patterns {
            let Some(found) = line.find(pat.as_str()) else {
                continue;
            };
            diags.push(import_diagnostic(ctx, rule, pat, found.span(), line.text()));
        }
    }
}

// One parse serves both trial outcomes. An import policy may need the same file.
fn active_trial(path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
    build_trial::applies(path)
        && [build_trial::INVALID, build_trial::STALE]
            .iter()
            .any(|id| config.effective_severity(id, Severity::Error).is_some())
}

fn matching_imports<'a>(
    path: &camino::Utf8Path,
    config: &'a LintpileConfig,
) -> impl Iterator<Item = &'a lintpile_core::ForbiddenImportRule> {
    let rules = &config.linters.arch.forbidden_imports;
    let enabled = !rules.is_empty()
        && config
            .effective_severity(RULE_FORBIDDEN_IMPORT, Severity::Error)
            .is_some();
    enabled
        .then(|| path.as_str().replace('\\', "/"))
        .into_iter()
        .flat_map(move |normalized| rules.iter().filter(move |rule| applies(&normalized, rule)))
}

fn applies(path: &str, rule: &lintpile_core::ForbiddenImportRule) -> bool {
    (rule.mode == ImportMode::Literal
        || camino::Utf8Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("rs")))
        && path_matches(path, &rule.files, &rule.exclude)
}

fn import_diagnostic(
    ctx: &FileContext,
    rule: &lintpile_core::ForbiddenImportRule,
    pat: &str,
    span: Span,
    context: &str,
) -> Diagnostic {
    let loc = ctx.location(span);
    let mut diag = Diagnostic::new(
        RULE_FORBIDDEN_IMPORT,
        LINTER_NAME,
        Severity::Error,
        format!("{} (matched `{pat}`)", rule.message),
        loc,
    )
    .with_category(RuleCategory::Architecture)
    .with_confidence(Confidence::High)
    .with_context_fingerprint(context);
    if let Some(hint_msg) = &rule.hint {
        diag = diag.with_hint(Hint::new(hint_msg.clone()));
    }
    diag
}

// Keep the display name and manifest together even when the name is not unique.
// An inherited edge can be changed by a manifest outside the group.
type ModuleGraph<'a> = DiGraph<(&'a str, &'a Utf8PathBuf), Option<&'a Utf8PathBuf>>;

struct BoundaryCheck<'a> {
    policy: &'a lintpile_core::DependencyBoundary,
    from: globset::GlobMatcher,
    forbid: GlobSet,
    findings: Vec<Diagnostic>,
}

impl<'a> BoundaryCheck<'a> {
    fn compile(policy: &'a lintpile_core::DependencyBoundary) -> Option<Self> {
        Some(Self {
            policy,
            from: Glob::new(&policy.from).ok()?.compile_matcher(),
            forbid: build_set(&policy.forbid)?,
            findings: Vec::new(),
        })
    }

    // rule-source: arch/forbidden-dependency edges
    fn report(
        &mut self,
        mod_name: &str,
        path: &Utf8PathBuf,
        info: &ModuleDepInfo,
        dep: &str,
        targets: &[&Utf8PathBuf],
    ) {
        let boundary = self.policy;
        let reason = boundary
            .reason
            .as_deref()
            .unwrap_or("violates configured architectural layer boundary");
        let hint_text = boundary.hint.clone().unwrap_or_else(|| {
            format!(
                "Remove `{dep}` from `{path}` or extract shared types into a lower-layer module."
            )
        });
        let mut diag = Diagnostic::new(
            RULE_FORBIDDEN_DEPENDENCY,
            LINTER_NAME,
            Severity::Error,
            format!("module `{mod_name}` must not depend on `{dep}`: {reason}"),
            info.locations
                .get(dep)
                .cloned()
                .unwrap_or_else(|| Location::file(path.clone())),
        )
        .with_category(RuleCategory::Architecture)
        .with_confidence(Confidence::High)
        .with_hint(Hint::new(hint_text));
        for &target in targets {
            diag = diag.with_related(Location::file(target.clone()), "dependency target");
        }
        // Direct bans cover the declaration even without a resolved target.
        if let Some(root) = info.inherited.get(dep) {
            diag = diag.with_related(Location::file(root.clone()), "workspace dependency");
        }
        self.findings.push(diag);
    }
}

/// Resolve each requested declaration once. Direct bans also apply to missing
/// targets, while only resolved edges enter the optional graph.
fn resolve_dependencies<'a>(
    modules: &'a DomainModules,
    checks: &mut [BoundaryCheck<'_>],
    mut graph: Option<&mut ModuleGraph<'a>>,
) {
    let mut nodes = BTreeMap::new();
    if let Some(graph) = &mut graph {
        nodes.extend(
            modules
                .declarations()
                .map(|(name, path, _)| (path, graph.add_node((name, path)))),
        );
    }
    for (mod_name, path, info) in modules.declarations() {
        let mut applicable: Vec<_> = checks
            .iter_mut()
            .filter(|check| check.from.is_match(mod_name))
            .collect();
        if graph.is_none() && applicable.is_empty() {
            continue;
        }
        let mut from = graph.as_mut().map(|graph| (graph, nodes[path]));
        for dep in &info.deps {
            let mut matched = applicable
                .iter_mut()
                .filter(|check| check.forbid.is_match(dep))
                .peekable();
            let banned = matched.peek().is_some();
            if !banned && from.is_none() {
                continue;
            }
            let mut targets = Vec::new();
            for (target, owner) in modules.targets(info, dep) {
                if let Some((graph, source)) = &mut from {
                    graph.add_edge(*source, nodes[target], owner);
                }
                if banned {
                    targets.push(target);
                }
            }
            for check in matched {
                check.report(mod_name, path, info, dep, &targets);
            }
        }
    }
}

// rule-source: arch/no-circular-dependencies kosaraju
fn check_dependency_cycles(graph: &ModuleGraph<'_>, diags: &mut Vec<Diagnostic>) {
    for scc in kosaraju_scc(graph).into_iter().filter(|c| c.len() > 1) {
        let group: BTreeSet<_> = scc.iter().map(|&idx| graph[idx].1).collect();
        let owners: BTreeSet<_> = scc
            .iter()
            .flat_map(|&idx| graph.edges(idx))
            .filter_map(|edge| {
                edge.weight()
                    .filter(|_| group.contains(graph[edge.target()].1))
            })
            .collect();
        let mut members: Vec<_> = scc.into_iter().map(|idx| graph[idx]).collect();
        members.sort_unstable();
        let names: Vec<_> = members.iter().map(|&(name, _)| name).collect();
        let mut diag = Diagnostic::new(
            RULE_NO_CIRCULAR_DEPENDENCIES,
            LINTER_NAME,
            Severity::Error,
            format!(
                "circular dependency cycle detected; group members: {}",
                names.join(", ")
            ),
            Location::file(members[0].1.clone()),
        )
        .with_category(RuleCategory::Architecture)
        .with_confidence(Confidence::High)
        .with_hint(
            Hint::new(
                "Break the cycle by extracting shared interfaces/traits into a lower-layer module.",
            )
            .with_steps([
                "Trace dependencies within this group to find which types the modules share.",
                "Move those types into a shared core module that both depend on.",
            ]),
        );
        for &(_, path) in &members[1..] {
            diag = diag.with_related(
                Location::file(path.clone()),
                "Member of the same cyclic dependency group",
            );
        }
        for &owner in owners.difference(&group) {
            diag = diag.with_related(Location::file(owner.clone()), "workspace dependency");
        }
        diags.push(diag);
    }
}

fn check_lakos_nccd_budget(count: usize, ccd: usize, max_nccd: f64, diags: &mut Vec<Diagnostic>) {
    if count < 4 {
        return;
    }
    let nccd = normalized_ccd(count, ccd);
    if nccd > max_nccd {
        diags.push(
            Diagnostic::new(
                RULE_HIGH_COUPLING_NCCD,
                LINTER_NAME,
                Severity::Warning,
                format!(
                    "workspace physical coupling NCCD = {nccd:.2} (CCD = {ccd} across {count} modules) exceeds budget {max_nccd:.2}"
                ),
                Location::file(Utf8PathBuf::from(".")),
            )
            .with_category(RuleCategory::Architecture)
            .with_confidence(Confidence::Medium)
            .with_hint(
                Hint::new("Flatten deep transitive dependency chains to keep incremental build and recook times fast.")
                    .with_steps([
                        "Identify modules with the highest transitive dependency count (CD).",
                        "Demote shared interfaces to leaf core modules and break unnecessary transitive re-exports.",
                    ]),
            ),
        );
    }
}

fn check_martin_stability(graph: &ModuleGraph<'_>, diags: &mut Vec<Diagnostic>) {
    let instability = martin_instability(graph);
    for from in graph.node_indices() {
        let (name, path) = graph[from];
        let from_i = instability[&from];
        if from_i > 0.3 {
            continue;
        }
        for to in graph.neighbors(from) {
            let (dep, target) = graph[to];
            let to_i = instability[&to];
            if to_i >= 0.8 {
                diags.push(
                    Diagnostic::new(
                        RULE_UNSTABLE_DEPENDENCY,
                        LINTER_NAME,
                        Severity::Warning,
                        format!(
                            "stable module `{name}` (I={from_i:.2}) depends on volatile module `{dep}` (I={to_i:.2})"
                        ),
                        Location::file(path.clone()),
                    )
                    .with_related(Location::file(target.clone()), "dependency target")
                    .with_category(RuleCategory::Architecture)
                    .with_confidence(Confidence::Medium)
                    .with_hint(Hint::new(
                        "Follow the Stable Dependencies Principle: depend in the direction of stability, or invert the dependency via an interface trait.",
                    )),
                );
            }
        }
    }
}

/// Computes John Lakos's `(CCD, NCCD)` over the directed module graph.
/// `CCD` = sum over all nodes `v` of `|Reachable(v)|` (including `v` itself).
/// `NCCD` = `CCD / CCD_balanced_binary_tree(N)`.
// rule-source: arch/high-coupling-nccd lakos
pub fn compute_lakos_nccd(graph: &DiGraph<String, ()>) -> (usize, f64) {
    let ccd = cumulative_dependencies(graph);
    (ccd, normalized_ccd(graph.node_count(), ccd))
}

fn cumulative_dependencies<N, E>(graph: &DiGraph<N, E>) -> usize {
    let mut bfs = Bfs::default();
    let mut ccd = 0;
    for start in graph.node_indices() {
        // Reuse the queue and visit map, not the previous root's discoveries.
        graph.reset_map(&mut bfs.discovered);
        bfs.discovered.visit(start);
        bfs.stack.push_back(start);
        ccd += (&mut bfs).iter(graph).count();
    }
    ccd
}

#[allow(clippy::cast_precision_loss)]
fn normalized_ccd(n: usize, ccd: usize) -> f64 {
    let ccd_bal = balanced_binary_tree_ccd(n);
    if ccd_bal == 0.0 {
        0.0
    } else {
        (ccd as f64) / ccd_bal
    }
}

#[allow(clippy::cast_precision_loss)]
fn balanced_binary_tree_ccd(n: usize) -> f64 {
    if n <= 1 {
        return n as f64;
    }
    // Exact Lakos formula for a complete binary tree of size N: (N + 1) * log2(N + 1) - N
    let nf = n as f64;
    ((nf + 1.0) * (nf + 1.0).log2() - nf).max(1.0)
}

/// Computes Robert C. Martin's Instability `I = Ce / (Ca + Ce)` per node.
pub fn compute_martin_instability(graph: &DiGraph<String, ()>) -> BTreeMap<NodeIndex, f64> {
    martin_instability(graph)
}

#[allow(clippy::cast_precision_loss)]
// rule-source: arch/unstable-dependency martin
fn martin_instability<N, E>(graph: &DiGraph<N, E>) -> BTreeMap<NodeIndex, f64> {
    let mut out = BTreeMap::new();
    for node in graph.node_indices() {
        let ce = graph
            .neighbors_directed(node, petgraph::Direction::Outgoing)
            .count();
        let ca = graph
            .neighbors_directed(node, petgraph::Direction::Incoming)
            .count();
        let total = ca + ce;
        let i = if total == 0 {
            0.0
        } else {
            (ce as f64) / (total as f64)
        };
        out.insert(node, i);
    }
    out
}

#[derive(Debug)]
struct ModuleDepInfo {
    deps: BTreeSet<String>,
    locations: BTreeMap<String, Location>,
    inherited: BTreeMap<String, Utf8PathBuf>,
    paths: BTreeMap<String, ExplicitTargets>,
}

// True when at least one inherited alias names this exact manifest.
// An empty map still prevents name fallback for an invalid explicit path.
type ExplicitTargets = BTreeMap<Utf8PathBuf, bool>;

#[derive(Debug, Deserialize)]
struct UnrealPluginDescriptor {
    #[serde(default, rename = "Plugins")]
    plugins: Vec<UnrealPluginRef>,
}

#[derive(Debug, Deserialize)]
struct UnrealPluginRef {
    #[serde(rename = "Name")]
    name: String,
    #[serde(default = "default_true", rename = "Enabled")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum Domain {
    Cargo,
    Assembly,
    Module,
    Plugin,
}

/// Direct policy sees every declaration. A name alone identifies a target
/// only if there is one candidate in this domain.
#[derive(Default)]
struct DomainModules {
    by_name: BTreeMap<String, BTreeMap<Utf8PathBuf, ModuleDepInfo>>,
}

impl DomainModules {
    fn insert(&mut self, name: String, path: &Utf8PathBuf, info: ModuleDepInfo) {
        self.by_name
            .entry(name)
            .or_default()
            .insert(path.clone(), info);
    }

    fn has_collisions(&self) -> bool {
        self.by_name.values().any(|group| group.len() > 1)
    }

    fn declarations(&self) -> impl Iterator<Item = (&str, &Utf8PathBuf, &ModuleDepInfo)> {
        self.by_name.iter().flat_map(|(name, group)| {
            group
                .iter()
                .map(move |(path, info)| (name.as_str(), path, info))
        })
    }

    fn targets<'a>(
        &'a self,
        source: &'a ModuleDepInfo,
        name: &str,
    ) -> impl Iterator<Item = (&'a Utf8PathBuf, Option<&'a Utf8PathBuf>)> {
        let owner = source.inherited.get(name);
        let candidates = self.by_name.get(name);
        // An explicit but missing path never falls back to the sole namesake.
        let paths = source.paths.get(name);
        let unique = candidates
            .filter(|group| paths.is_none() && group.len() == 1)
            .and_then(|group| group.keys().next());
        unique.into_iter().map(move |target| (target, owner)).chain(
            paths
                .into_iter()
                .flatten()
                .filter_map(move |(path, inherited)| {
                    candidates?
                        .get_key_value(path)
                        .map(|(manifest, _)| (manifest, owner.filter(|_| *inherited)))
                }),
        )
    }
}

#[derive(Default)]
struct ModuleInventory {
    registrations: Vec<external::Registration>,
    domains: BTreeMap<Domain, DomainModules>,
    partial: bool,
}

fn unity_exclusion_candidate(path: &camino::Utf8Path) -> bool {
    let mut parts = path.iter();
    path.extension() == Some("asmdef")
        && matches!(parts.next(), Some("Assets" | "Packages"))
        && parts.any(|part| part.ends_with('~'))
}

fn ignored_assembly(path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
    unity_exclusion_candidate(path)
        && config.targets.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("unity")
                && lintpile_core::version::unity_release(value).is_some()
        })
}

// Unity assemblies and Unreal plugin descriptors accept one leading UTF-8
// signature. Leave the original text intact for byte limits and file checks.
fn game_json<'a, T: Deserialize<'a>>(text: &'a str) -> Option<T> {
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()
}

impl ModuleInventory {
    fn parse_module_manifest(
        &mut self,
        rel_path: &camino::Utf8Path,
        text: &str,
    ) -> Option<(Domain, String, ModuleDepInfo)> {
        let fname = rel_path.file_name()?;
        let mut locations = BTreeMap::new();
        let (domain, name, deps) = if let Some(module) = fname.strip_suffix(".Build.cs") {
            let parsed = build_cs::dependencies(text, rel_path)?;
            self.partial |= parsed.has_errors;
            self.registrations.extend(parsed.registrations);
            locations = parsed.locations;
            (
                Domain::Module,
                module.to_owned(),
                locations.keys().cloned().collect(),
            )
        } else if fname.ends_with(".asmdef") {
            let parsed = game_json::<UnityAsmdef>(text)?;
            (
                Domain::Assembly,
                parsed.name,
                parsed.references.into_iter().collect(),
            )
        } else {
            let plugin = fname.strip_suffix(".uplugin")?;
            let parsed = game_json::<UnrealPluginDescriptor>(text)?;
            let deps = parsed
                .plugins
                .into_iter()
                .filter(|p| p.enabled)
                .map(|p| p.name)
                .collect();
            (Domain::Plugin, plugin.to_owned(), deps)
        };
        Some((
            domain,
            name,
            ModuleDepInfo {
                deps,
                locations,
                inherited: BTreeMap::new(),
                paths: BTreeMap::new(),
            },
        ))
    }
}

fn build_set(patterns: &[String]) -> Option<GlobSet> {
    if patterns.is_empty() {
        return None;
    }
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            b.add(g);
        }
    }
    b.build().ok()
}

fn path_matches(norm_path: &str, includes: &[String], excludes: &[String]) -> bool {
    if let Some(ex) = build_set(excludes)
        && ex.is_match(norm_path)
    {
        return false;
    }
    if let Some(inc) = build_set(includes) {
        return inc.is_match(norm_path);
    }
    false
}

#[cfg(test)]
mod tests {
    use lintpile_core::{DependencyBoundary, ForbiddenImportRule};
    use lintpile_test_support::workspace;

    use super::*;

    #[test]
    fn game_json_accepts_only_one_initial_bom_and_preserves_embedded_text() {
        let mut inventory = ModuleInventory::default();
        for (name, json) in [
            (
                "Game.asmdef",
                "{\"name\":\"Game\",\"references\":[\"Editor\u{feff}Tools\"]}",
            ),
            (
                "Game.uplugin",
                "{\"Plugins\":[{\"Name\":\"Editor\u{feff}Tools\"}]}",
            ),
        ] {
            let path = camino::Utf8Path::new(name);
            let (_, _, info) = inventory
                .parse_module_manifest(path, &format!("\u{feff}{json}"))
                .unwrap();
            assert!(info.deps.contains("Editor\u{feff}Tools"));
            for invalid in [
                format!("\u{feff}\u{feff}{json}"),
                format!(" \u{feff}{json}"),
                "\u{feff}{".into(),
            ] {
                assert!(inventory.parse_module_manifest(path, &invalid).is_none());
            }
        }
    }

    #[test]
    fn namesakes_keep_separate_edges_and_one_workspace_budget() {
        let ws = workspace([
            ("A.asmdef", br#"{"name":"A","references":["B"]}"#.to_vec()),
            ("B.asmdef", br#"{"name":"B"}"#.to_vec()),
            ("A.uplugin", br#"{"Plugins":[{"Name":"B"}]}"#.to_vec()),
            ("B.Build.cs", b"class B {}".to_vec()),
        ]);
        let mut cfg = LintpileConfig::default();
        cfg.linters.arch.max_nccd = Some(0.0);
        cfg.linters.arch.boundaries.push(DependencyBoundary {
            from: "A".into(),
            forbid: vec!["B".into()],
            reason: None,
            hint: None,
        });
        let hits = ArchLinter.check_workspace(&ws, &cfg);
        assert_eq!(hits.len(), 3);
        let assembly = hits.iter().find(|d| d.location.path == "A.asmdef").unwrap();
        assert_eq!(assembly.related[0].location.path, "B.asmdef");
        let plugin = hits
            .iter()
            .find(|d| d.location.path == "A.uplugin")
            .unwrap();
        assert_eq!(plugin.rule_id, RULE_FORBIDDEN_DEPENDENCY);
        assert_eq!(plugin.related, Vec::new());
        // Four nodes contribute themselves and only the assembly edge resolves.
        assert!(hits.iter().any(|d| d.rule_id == RULE_HIGH_COUPLING_NCCD
            && d.message.contains("CCD = 5 across 4 modules")));
    }

    #[test]
    fn detects_layer_boundary_violation_and_cycles() {
        let a_toml = b"[package]\nname = \"crate-a\"\n[dependencies]\ncrate-b = \"0.1\"\n".to_vec();
        let b_toml = b"[package]\nname = \"crate-b\"\n[dependencies]\ncrate-a = \"0.1\"\n".to_vec();
        let ws = workspace([
            ("crates/a/Cargo.toml", a_toml),
            ("crates/b/Cargo.toml", b_toml),
        ]);
        let mut cfg = LintpileConfig::default();
        cfg.linters.arch.boundaries.push(DependencyBoundary {
            from: "crate-a".to_string(),
            forbid: vec!["crate-b".to_string()],
            reason: Some("lower layer cannot depend on upper layer".to_string()),
            hint: None,
        });

        let diags = ArchLinter::new().check_workspace(&ws, &cfg);
        assert!(diags.iter().any(|d| d.rule_id == RULE_FORBIDDEN_DEPENDENCY));
        assert!(diags
            .iter()
            .any(|d| d.rule_id == RULE_NO_CIRCULAR_DEPENDENCIES));
    }

    #[test]
    fn parses_unreal_build_cs_and_unity_asmdef_boundaries() {
        let ue_cs = br#"
public class MyGameRuntime : ModuleRules {
    public MyGameRuntime(ReadOnlyTargetRules Target) : base(Target) {
        PublicDependencyModuleNames.AddRange(new string[] { "Core", "UnrealEd" });
    }
}
"#
        .to_vec();
        let unity_asm = br#"{ "name": "Game.Runtime", "references": ["Game.Editor"] }"#.to_vec();

        let ws = workspace([
            ("Source/MyGameRuntime/MyGameRuntime.Build.cs", ue_cs),
            ("Assets/Runtime/Game.Runtime.asmdef", unity_asm),
        ]);
        let mut cfg = LintpileConfig::default();
        cfg.linters.arch.boundaries.push(DependencyBoundary {
            from: "*Runtime*".into(),
            forbid: vec!["UnrealEd".into(), "*Editor*".into()],
            reason: Some("Runtime modules must not depend on Editor modules".into()),
            hint: None,
        });

        let diags = ArchLinter::new().check_workspace(&ws, &cfg);
        let mut paths: Vec<_> = diags
            .iter()
            .filter(|d| d.rule_id == RULE_FORBIDDEN_DEPENDENCY)
            .map(|d| d.location.path.as_str())
            .collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "Assets/Runtime/Game.Runtime.asmdef",
                "Source/MyGameRuntime/MyGameRuntime.Build.cs",
            ]
        );
    }

    #[test]
    fn detects_forbidden_direct_fs_import_in_rule_crate() {
        let mut cfg = LintpileConfig::default();
        cfg.linters
            .arch
            .forbidden_imports
            .push(ForbiddenImportRule {
                mode: ImportMode::Literal,
                name: Some("no-direct-fs".into()),
                files: vec!["crates/lintpile-files/src/**".into()],
                exclude: vec![],
                patterns: vec!["std::fs".into()],
                message: "Rule crates must not call std::fs directly".into(),
                hint: Some("Use FileContext or WorkspaceContext.fs instead.".into()),
            });

        let src = b"// docs mention std::fs\r\nfn bad() { let _ = std::fs::read(\"x\"); }\n";
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("crates/lintpile-files/src/lib.rs"),
            Utf8PathBuf::from("crates/lintpile-files/src/lib.rs"),
            src.to_vec(),
        );
        let diags = ArchLinter::new().check_file(&ctx, &cfg);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, RULE_FORBIDDEN_IMPORT);
        let start = "// docs mention std::fs\r\nfn bad() { let _ = ".len();
        assert_eq!(
            diags[0].location.span,
            Some(Span::new(start, start + "std::fs".len()))
        );
        assert_eq!(diags[0].location.line_col.map(|l| l.line), Some(2));
    }

    #[test]
    fn coupling_counts_each_dependency_once_per_root() {
        let mut graph = DiGraph::<(), ()>::new();
        let [a, b, c, d, _isolated] = [(); 5].map(|()| graph.add_node(()));
        // Diamond with a repeated edge, a cycle and a self-loop.
        graph.extend_with_edges([(a, b), (a, b), (a, c), (b, d), (c, d), (d, b), (d, d)]);
        assert_eq!(cumulative_dependencies(&graph), 4 + 2 + 3 + 2 + 1);
    }

    #[test]
    fn lakos_nccd_and_martin_instability_compute_expected_metrics() {
        // Complete chain A -> B -> C -> D has high CCD = 4+3+2+1 = 10
        let mut graph = DiGraph::<String, ()>::new();
        let mod_a = graph.add_node("A".into());
        let mod_b = graph.add_node("B".into());
        let mod_c = graph.add_node("C".into());
        let mod_d = graph.add_node("D".into());
        graph.add_edge(mod_a, mod_b, ());
        graph.add_edge(mod_b, mod_c, ());
        graph.add_edge(mod_c, mod_d, ());

        let (ccd, nccd) = compute_lakos_nccd(&graph);
        assert_eq!(ccd, 10);
        assert!(nccd > 1.2);

        let inst = compute_martin_instability(&graph);
        assert!((inst[&mod_a] - 1.0).abs() < f64::EPSILON); // leaf caller: Ce=1, Ca=0 -> I=1.0
        assert!((inst[&mod_d] - 0.0).abs() < f64::EPSILON); // pure foundation: Ce=0, Ca=1 -> I=0.0
    }
}
