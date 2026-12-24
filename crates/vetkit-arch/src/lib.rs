use std::collections::{BTreeMap, BTreeSet, VecDeque};

use camino::Utf8PathBuf;
use globset::{Glob, GlobSet, GlobSetBuilder};
use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use serde::Deserialize;
use vetkit_core::{
    Confidence, Diagnostic, FileContext, Hint, Linter, Location, RuleCategory, RuleMetadata,
    Severity, Span, VetkitConfig, WorkspaceContext,
};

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
/// - Acyclic dependency graphs via Tarjan's SCC (`arch/no-circular-dependencies`)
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
        docs_url: None,
    }
}

impl Linter for ArchLinter {
    fn expects_source(&self, path: &camino::Utf8Path, config: &VetkitConfig) -> bool {
        let cfg = &config.linters.arch;
        if !cfg.enabled || cfg.forbidden_imports.is_empty() {
            return false;
        }
        let normalized = path.as_str().replace('\\', "/");
        cfg.forbidden_imports
            .iter()
            .any(|rule| path_matches(&normalized, &rule.files, &rule.exclude))
    }

    fn name(&self) -> &str {
        LINTER_NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![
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
                "Detects dependency cycles across workspace crates/modules/assemblies using Tarjan's SCC algorithm.",
                Severity::Error,
                Confidence::High,
                &["architecture", "dependencies", "graph"],
            ),
            arch_meta(
                RULE_FORBIDDEN_IMPORT,
                "Forbid disallowed API or module imports in scoped paths",
                // vetkit-ignore-next-line[arch/forbidden-import]: rule description string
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

    fn check_file(&self, ctx: &FileContext, config: &VetkitConfig) -> Vec<Diagnostic> {
        let cfg = &config.linters.arch;
        if !cfg.enabled || ctx.is_binary || cfg.forbidden_imports.is_empty() {
            return Vec::new();
        }
        let Some(text) = ctx.text() else {
            return Vec::new();
        };

        let norm_path = ctx.rel_path.as_str().replace('\\', "/");
        let matching_rules: Vec<_> = cfg
            .forbidden_imports
            .iter()
            .filter(|rule| path_matches(&norm_path, &rule.files, &rule.exclude))
            .collect();
        if matching_rules.is_empty() {
            return Vec::new();
        }

        let mut diags = Vec::new();
        let mut offset = 0usize;
        for raw_line in text.split_inclusive('\n') {
            let line = raw_line.trim_end_matches(['\r', '\n']);
            if !is_comment_line(line) {
                scan_line_forbidden_imports(ctx, line, offset, &matching_rules, &mut diags);
            }
            offset += raw_line.len();
        }
        diags
    }

    fn is_workspace_manifest(&self, path: &camino::Utf8Path) -> bool {
        path.file_name().is_some_and(|name| {
            name == "Cargo.toml"
                || name.ends_with(".asmdef")
                || name.ends_with(".Build.cs")
                || name.ends_with(".uplugin")
        })
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, config: &VetkitConfig) -> Vec<Diagnostic> {
        let cfg = &config.linters.arch;
        if !cfg.enabled {
            return Vec::new();
        }
        let modules = load_workspace_module_deps(ctx);
        if modules.is_empty() {
            return Vec::new();
        }

        let mut diags = Vec::new();
        check_dependency_boundaries(&modules, &cfg.boundaries, &mut diags);
        let (graph, nodes) = build_module_graph(&modules);

        if cfg.check_circular_dependencies {
            check_dependency_cycles(&graph, &modules, &mut diags);
        }
        if let Some(max_nccd) = cfg.max_nccd {
            check_lakos_nccd_budget(&graph, max_nccd, &mut diags);
        }
        if cfg.check_stable_dependencies {
            check_martin_stability(&graph, &nodes, &modules, &mut diags);
        }
        diags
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
    line: &str,
    offset: usize,
    rules: &[&vetkit_core::ForbiddenImportRule],
    diags: &mut Vec<Diagnostic>,
) {
    for rule in rules {
        for pat in &rule.patterns {
            let Some(pos) = line.find(pat.as_str()) else {
                continue;
            };
            let span = Span::new(offset + pos, offset + pos + pat.len());
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            let mut diag = Diagnostic::new(
                RULE_FORBIDDEN_IMPORT,
                LINTER_NAME,
                Severity::Error,
                format!("{} (matched `{pat}`)", rule.message),
                loc,
            )
            .with_category(RuleCategory::Architecture)
            .with_confidence(Confidence::High)
            .with_context_fingerprint(line);
            if let Some(hint_msg) = &rule.hint {
                diag = diag.with_hint(Hint::new(hint_msg.clone()));
            }
            diags.push(diag);
        }
    }
}

fn check_dependency_boundaries(
    modules: &BTreeMap<String, ModuleDepInfo>,
    boundaries: &[vetkit_core::DependencyBoundary],
    diags: &mut Vec<Diagnostic>,
) {
    for boundary in boundaries {
        let from_matcher = Glob::new(&boundary.from).ok().map(|g| g.compile_matcher());
        let forbid_set = build_set(&boundary.forbid);
        let (Some(from_m), Some(forbid_m)) = (from_matcher, forbid_set) else {
            continue;
        };

        for (mod_name, info) in modules.iter().filter(|(name, _)| from_m.is_match(name)) {
            for dep in info.deps.iter().filter(|dep| forbid_m.is_match(dep)) {
                let reason = boundary
                    .reason
                    .as_deref()
                    .unwrap_or("violates configured architectural layer boundary");
                let hint_text = boundary.hint.clone().unwrap_or_else(|| {
                    format!(
                        "Remove `{dep}` from `{}` or extract shared types into a lower-layer module.",
                        info.manifest_path
                    )
                });
                let mut diag = Diagnostic::new(
                    RULE_FORBIDDEN_DEPENDENCY,
                    LINTER_NAME,
                    Severity::Error,
                    format!("module `{mod_name}` must not depend on `{dep}`: {reason}"),
                    Location::file(info.manifest_path.clone()),
                )
                .with_category(RuleCategory::Architecture)
                .with_confidence(Confidence::High)
                .with_hint(Hint::new(hint_text));
                if let Some(target) = modules.get(dep) {
                    diag = diag.with_related(
                        Location::file(target.manifest_path.clone()),
                        "dependency target",
                    );
                }
                diags.push(diag);
            }
        }
    }
}

fn build_module_graph(
    modules: &BTreeMap<String, ModuleDepInfo>,
) -> (DiGraph<String, ()>, BTreeMap<String, NodeIndex>) {
    let mut graph = DiGraph::<String, ()>::new();
    let mut nodes = BTreeMap::new();
    for name in modules.keys() {
        nodes.insert(name.clone(), graph.add_node(name.clone()));
    }
    for (name, info) in modules {
        if let Some(&from_idx) = nodes.get(name) {
            for dep in &info.deps {
                if let Some(&to_idx) = nodes.get(dep) {
                    graph.add_edge(from_idx, to_idx, ());
                }
            }
        }
    }
    (graph, nodes)
}

fn check_dependency_cycles(
    graph: &DiGraph<String, ()>,
    modules: &BTreeMap<String, ModuleDepInfo>,
    diags: &mut Vec<Diagnostic>,
) {
    for scc in tarjan_scc(graph).into_iter().filter(|c| c.len() > 1) {
        let mut names: Vec<String> = scc
            .iter()
            .filter_map(|idx| graph.node_weight(*idx).cloned())
            .collect();
        names.sort();
        let primary = &names[0];
        let manifest_path = modules.get(primary).map_or_else(
            || Utf8PathBuf::from("Cargo.toml"),
            |i| i.manifest_path.clone(),
        );
        let mut diag = Diagnostic::new(
            RULE_NO_CIRCULAR_DEPENDENCIES,
            LINTER_NAME,
            Severity::Error,
            format!(
                "circular dependency cycle detected: {}",
                names.join(" <-> ")
            ),
            Location::file(manifest_path),
        )
        .with_category(RuleCategory::Architecture)
        .with_confidence(Confidence::High)
        .with_hint(
            Hint::new(
                "Break the cycle by extracting shared interfaces/traits into a lower-layer module.",
            )
            .with_steps([
                "Identify the shared types causing the bidirectional dependency.",
                "Move those types into a shared core module that both depend on.",
            ]),
        );
        for other in &names[1..] {
            if let Some(other_info) = modules.get(other) {
                diag = diag.with_related(
                    Location::file(other_info.manifest_path.clone()),
                    format!("participates in cycle with `{primary}`"),
                );
            }
        }
        diags.push(diag);
    }
}

fn check_lakos_nccd_budget(
    graph: &DiGraph<String, ()>,
    max_nccd: f64,
    diags: &mut Vec<Diagnostic>,
) {
    if graph.node_count() < 4 {
        return;
    }
    let (ccd, nccd) = compute_lakos_nccd(graph);
    if nccd > max_nccd {
        diags.push(
            Diagnostic::new(
                RULE_HIGH_COUPLING_NCCD,
                LINTER_NAME,
                Severity::Warning,
                format!(
                    "workspace physical coupling NCCD = {nccd:.2} (CCD = {ccd} across {} modules) exceeds budget {max_nccd:.2}",
                    graph.node_count()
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

fn check_martin_stability(
    graph: &DiGraph<String, ()>,
    nodes: &BTreeMap<String, NodeIndex>,
    modules: &BTreeMap<String, ModuleDepInfo>,
    diags: &mut Vec<Diagnostic>,
) {
    let instability = compute_martin_instability(graph);
    for (name, info) in modules {
        let Some(&from_idx) = nodes.get(name) else {
            continue;
        };
        let from_i = instability.get(&from_idx).copied().unwrap_or(0.5);
        if from_i > 0.3 {
            continue;
        }
        for dep in &info.deps {
            let Some(&to_idx) = nodes.get(dep) else {
                continue;
            };
            let to_i = instability.get(&to_idx).copied().unwrap_or(0.5);
            if to_i >= 0.8 {
                diags.push(
                    Diagnostic::new(
                        RULE_UNSTABLE_DEPENDENCY,
                        LINTER_NAME,
                        Severity::Warning,
                        format!(
                            "stable module `{name}` (I={from_i:.2}) depends on volatile module `{dep}` (I={to_i:.2})"
                        ),
                        Location::file(info.manifest_path.clone()),
                    )
                    .with_related(Location::file(modules[dep].manifest_path.clone()), "dependency target")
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
#[allow(clippy::cast_precision_loss)]
pub fn compute_lakos_nccd(graph: &DiGraph<String, ()>) -> (usize, f64) {
    let n = graph.node_count();
    if n == 0 {
        return (0, 0.0);
    }

    let mut ccd = 0usize;
    for start in graph.node_indices() {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(start);
        queue.push_back(start);
        while let Some(curr) = queue.pop_front() {
            for next in graph.neighbors(curr) {
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        ccd += visited.len();
    }

    let ccd_bal = balanced_binary_tree_ccd(n);
    let nccd = if ccd_bal == 0.0 {
        0.0
    } else {
        (ccd as f64) / ccd_bal
    };
    (ccd, nccd)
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
#[allow(clippy::cast_precision_loss)]
pub fn compute_martin_instability(graph: &DiGraph<String, ()>) -> BTreeMap<NodeIndex, f64> {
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
    manifest_path: Utf8PathBuf,
    deps: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
struct MinimalCargoManifest {
    package: Option<MinimalPackage>,
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
    #[serde(default, rename = "build-dependencies")]
    build_dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
struct MinimalPackage {
    name: String,
}

#[derive(Debug, Deserialize)]
struct UnityAsmdef {
    name: String,
    #[serde(default)]
    references: Vec<String>,
}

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

/// Polyglot workspace module extractor supporting Rust `Cargo.toml`, Unity `*.asmdef`,
/// and Unreal `*.Build.cs` & `*.uplugin`.
fn load_workspace_module_deps(ctx: &WorkspaceContext) -> BTreeMap<String, ModuleDepInfo> {
    let mut out = BTreeMap::new();
    for file in &ctx.files {
        if let Some((name, deps)) = parse_module_manifest(ctx, &file.rel_path) {
            out.insert(
                name,
                ModuleDepInfo {
                    manifest_path: file.rel_path.clone(),
                    deps,
                },
            );
        }
    }
    out
}

fn parse_module_manifest(
    ctx: &WorkspaceContext,
    rel_path: &camino::Utf8Path,
) -> Option<(String, BTreeSet<String>)> {
    let fname = rel_path.file_name()?;
    if fname == "Cargo.toml" {
        parse_cargo_deps(ctx, rel_path)
    } else if fname.ends_with(".asmdef") {
        parse_unity_asmdef(ctx, rel_path)
    } else if fname.ends_with(".Build.cs") {
        parse_unreal_build_cs(ctx, rel_path, fname)
    } else if fname.ends_with(".uplugin") {
        parse_unreal_uplugin(ctx, rel_path, fname)
    } else {
        None
    }
}

fn parse_cargo_deps(
    ctx: &WorkspaceContext,
    rel_path: &camino::Utf8Path,
) -> Option<(String, BTreeSet<String>)> {
    let bytes = ctx.fs.read_bytes(rel_path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let parsed = toml::from_str::<MinimalCargoManifest>(&text).ok()?;
    let pkg = parsed.package?;
    let mut deps = BTreeSet::new();
    for (name, val) in parsed
        .dependencies
        .into_iter()
        .chain(parsed.build_dependencies)
    {
        let is_optional = val
            .as_table()
            .and_then(|t| t.get("optional"))
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        if !is_optional {
            // Cargo uses the local alias as the dependency key and the actual
            // package name for the workspace graph.
            let package = val.get("package").and_then(toml::Value::as_str);
            deps.insert(package.map_or(name, str::to_owned));
        }
    }
    Some((pkg.name, deps))
}

fn parse_unity_asmdef(
    ctx: &WorkspaceContext,
    rel_path: &camino::Utf8Path,
) -> Option<(String, BTreeSet<String>)> {
    let bytes = ctx.fs.read_bytes(rel_path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let parsed = serde_json::from_str::<UnityAsmdef>(&text).ok()?;
    let deps = parsed.references.into_iter().collect();
    Some((parsed.name, deps))
}

fn parse_unreal_uplugin(
    ctx: &WorkspaceContext,
    rel_path: &camino::Utf8Path,
    fname: &str,
) -> Option<(String, BTreeSet<String>)> {
    let bytes = ctx.fs.read_bytes(rel_path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let parsed = serde_json::from_str::<UnrealPluginDescriptor>(&text).ok()?;
    let plugin_name = fname.strip_suffix(".uplugin")?.to_string();
    let deps = parsed
        .plugins
        .into_iter()
        .filter(|p| p.enabled)
        .map(|p| p.name)
        .collect();
    Some((plugin_name, deps))
}

/// Extracts `PublicDependencyModuleNames` & `PrivateDependencyModuleNames` from Unreal `.Build.cs`.
fn parse_unreal_build_cs(
    ctx: &WorkspaceContext,
    rel_path: &camino::Utf8Path,
    fname: &str,
) -> Option<(String, BTreeSet<String>)> {
    let bytes = ctx.fs.read_bytes(rel_path).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let mod_name = fname.strip_suffix(".Build.cs")?.to_string();
    let mut deps = BTreeSet::new();

    for key in [
        "PublicDependencyModuleNames",
        "PrivateDependencyModuleNames",
        "DynamicallyLoadedModuleNames",
    ] {
        let mut search_from = 0usize;
        while let Some(pos) = text[search_from..].find(key) {
            let abs = search_from + pos + key.len();
            if let Some(semi) = text[abs..].find(';') {
                let stmt = &text[abs..abs + semi];
                extract_quoted_strings(stmt, &mut deps);
                search_from = abs + semi + 1;
            } else {
                break;
            }
        }
    }
    Some((mod_name, deps))
}

fn extract_quoted_strings(snippet: &str, out: &mut BTreeSet<String>) {
    let bytes = snippet.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i < bytes.len() && i > start {
                out.insert(snippet[start..i].to_string());
            }
        }
        i += 1;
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
    if let Some(ex) = build_set(excludes) {
        if ex.is_match(norm_path) {
            return false;
        }
    }
    if let Some(inc) = build_set(includes) {
        return inc.is_match(norm_path);
    }
    false
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vetkit_core::{
        DependencyBoundary, FileMetadata, ForbiddenImportRule, MemoryReadOnlyFs,
        WorkspaceFileSummary,
    };

    use super::*;

    #[test]
    fn detects_layer_boundary_violation_and_cycles() {
        let mut mem = MemoryReadOnlyFs::new();
        let a_toml = b"[package]\nname = \"crate-a\"\n[dependencies]\ncrate-b = \"0.1\"\n".to_vec();
        let b_toml = b"[package]\nname = \"crate-b\"\n[dependencies]\ncrate-a = \"0.1\"\n".to_vec();
        mem.insert("crates/a/Cargo.toml", a_toml, FileMetadata::default());
        mem.insert("crates/b/Cargo.toml", b_toml, FileMetadata::default());

        let ws = WorkspaceContext {
            root: Utf8PathBuf::from("."),
            files: vec![
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("crates/a/Cargo.toml"),
                    rel_path: Utf8PathBuf::from("crates/a/Cargo.toml"),
                    is_binary: false,
                    size: 64,
                    metadata: FileMetadata::default(),
                },
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("crates/b/Cargo.toml"),
                    rel_path: Utf8PathBuf::from("crates/b/Cargo.toml"),
                    is_binary: false,
                    size: 64,
                    metadata: FileMetadata::default(),
                },
            ],
            fs: Arc::new(mem),
        };

        let mut cfg = VetkitConfig::default();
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
        let mut mem = MemoryReadOnlyFs::new();
        let ue_cs = br#"
public class MyGameRuntime : ModuleRules {
    public MyGameRuntime(ReadOnlyTargetRules Target) : base(Target) {
        PublicDependencyModuleNames.AddRange(new string[] { "Core", "UnrealEd" });
    }
}
"#
        .to_vec();
        let unity_asm = br#"{ "name": "Game.Runtime", "references": ["Game.Editor"] }"#.to_vec();

        mem.insert(
            "Source/MyGameRuntime/MyGameRuntime.Build.cs",
            ue_cs,
            FileMetadata::default(),
        );
        mem.insert(
            "Assets/Runtime/Game.Runtime.asmdef",
            unity_asm,
            FileMetadata::default(),
        );

        let ws = WorkspaceContext {
            root: Utf8PathBuf::from("."),
            files: vec![
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("Source/MyGameRuntime/MyGameRuntime.Build.cs"),
                    rel_path: Utf8PathBuf::from("Source/MyGameRuntime/MyGameRuntime.Build.cs"),
                    is_binary: false,
                    size: 150,
                    metadata: FileMetadata::default(),
                },
                WorkspaceFileSummary {
                    abs_path: Utf8PathBuf::from("Assets/Runtime/Game.Runtime.asmdef"),
                    rel_path: Utf8PathBuf::from("Assets/Runtime/Game.Runtime.asmdef"),
                    is_binary: false,
                    size: 70,
                    metadata: FileMetadata::default(),
                },
            ],
            fs: Arc::new(mem),
        };

        let mut cfg = VetkitConfig::default();
        cfg.linters.arch.boundaries.push(DependencyBoundary {
            from: "*Runtime*".into(),
            forbid: vec!["UnrealEd".into(), "*Editor*".into()],
            reason: Some("Runtime modules must not depend on Editor modules".into()),
            hint: None,
        });

        let diags = ArchLinter::new().check_workspace(&ws, &cfg);
        let hits: Vec<_> = diags
            .iter()
            .filter(|d| d.rule_id == RULE_FORBIDDEN_DEPENDENCY)
            .collect();
        assert_eq!(hits.len(), 2);
    }

    #[test]
    fn detects_forbidden_direct_fs_import_in_rule_crate() {
        let mut cfg = VetkitConfig::default();
        cfg.linters
            .arch
            .forbidden_imports
            .push(ForbiddenImportRule {
                name: Some("no-direct-fs".into()),
                files: vec!["crates/vetkit-files/src/**".into()],
                exclude: vec![],
                // vetkit-ignore-next-line[arch/forbidden-import]: unit test fixture
                patterns: vec!["std::fs".into()],
                // vetkit-ignore-next-line[arch/forbidden-import]: unit test fixture
                message: "Rule crates must not call std::fs directly".into(),
                hint: Some("Use FileContext or WorkspaceContext.fs instead.".into()),
            });

        // vetkit-ignore-next-line[arch/forbidden-import]: unit test fixture
        let src = b"// docs mention std::fs\nfn bad() { let _ = std::fs::read(\"x\"); }\n";
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("crates/vetkit-files/src/lib.rs"),
            Utf8PathBuf::from("crates/vetkit-files/src/lib.rs"),
            src.to_vec(),
        );
        let diags = ArchLinter::new().check_file(&ctx, &cfg);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, RULE_FORBIDDEN_IMPORT);
        assert_eq!(diags[0].location.line_col.map(|l| l.line), Some(2));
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
