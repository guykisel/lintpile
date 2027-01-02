mod tags;
pub use tags::RuleTags;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Confidence, RuleCategory, Severity};

/// Root configuration loaded from `lintpile.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LintpileConfig {
    /// Optional JSON Schema pointer for editor autocompletion.
    #[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Composable presets (`preset:files-strict`, `preset:ai-smells-advisory`) or relative TOML files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extends: Vec<String>,
    /// Target language, runtime, and game-engine versions (e.g. `cpp = "20"`, `python = "3.12"`, `unreal = "5.5"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<String, String>,
    pub policy: PolicyConfig,
    pub workspace: WorkspaceConfig,
    /// Exact metadata tag to severity default. Individual `[rules]` entries take precedence.
    #[serde(skip_serializing_if = "RuleTags::is_empty")]
    pub rule_tags: RuleTags,
    /// Per-rule severity overrides (`off`, `hint`, `info`, `warning`, `error`).
    pub rules: BTreeMap<String, RuleSeverityOverride>,
    /// Winning file per override. Diagnostic context only, not policy or cache input.
    #[serde(skip)]
    pub rule_sources: BTreeMap<String, Utf8PathBuf>,
    /// All loaded TOML identities, including parents with no winning overrides.
    /// Canonical disk paths or normalized submission-relative paths, not policy.
    #[serde(skip)]
    pub config_files: BTreeSet<Utf8PathBuf>,
    pub linters: LintersConfig,
    pub output: OutputConfig,
    pub telemetry: TelemetryConfig,
}

/// CI gating & advisory rollout policy separating hard failures from agent hints.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PolicyConfig {
    /// Minimum severity required to fail the CLI exit code.
    pub fail_on_severity: Severity,
    /// Categories eligible to fail the CLI exit code (empty means all categories).
    /// By default `smell` findings are advisory warnings/hints for agents rather than hard failures.
    pub fail_on_categories: Vec<RuleCategory>,
    /// Minimum confidence required to fail the CLI exit code.
    pub min_fail_confidence: Confidence,
    /// Shadow rollout mode: report & log telemetry without ever failing the exit code.
    pub shadow: bool,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            fail_on_severity: Severity::Error,
            fail_on_categories: vec![
                RuleCategory::Correctness,
                RuleCategory::Security,
                RuleCategory::Hygiene,
                RuleCategory::Architecture,
                RuleCategory::Performance,
            ],
            min_fail_confidence: Confidence::High,
            shadow: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RuleSeverityOverride {
    Off,
    Hint,
    Info,
    Warning,
    Error,
}

impl RuleSeverityOverride {
    pub fn to_severity(self) -> Option<Severity> {
        match self {
            Self::Off => None,
            Self::Hint => Some(Severity::Hint),
            Self::Info => Some(Severity::Info),
            Self::Warning => Some(Severity::Warning),
            Self::Error => Some(Severity::Error),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum VcsSetting {
    #[default]
    Auto,
    Git,
    Perforce,
    Lore,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "target inference, cache eligibility and each observation opt-in are independent"
)]
pub struct WorkspaceConfig {
    pub vcs: VcsSetting,
    /// Infer missing game engine targets from local project descriptors.
    pub detect_targets: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    #[schemars(with = "Option<String>")]
    pub baseline: Option<Utf8PathBuf>,
    /// Enable content-addressed blake3 incremental disk cache (huge speedup on large repos).
    pub cache: bool,
    /// Reuse bounded Python call observations in the trusted workspace disk cache.
    pub cache_script_calls: bool,
    /// Store complete Unreal header import names in the trusted workspace disk cache.
    pub cache_package_imports: bool,
    /// Optional custom cache directory (defaults to `~/.lintpile-cache`, outside `OneDrive`).
    #[schemars(with = "Option<String>")]
    pub cache_dir: Option<Utf8PathBuf>,
    /// Files larger than this byte threshold skip full in-memory text loading (metadata rules still run).
    pub max_text_read_bytes: u64,
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            vcs: VcsSetting::Auto,
            detect_targets: true,
            include: Vec::new(),
            exclude: vec![
                ".git/**".to_string(),
                "target/**".to_string(),
                "node_modules/**".to_string(),
            ],
            baseline: None,
            cache: true,
            cache_script_calls: false,
            cache_package_imports: false,
            cache_dir: None,
            max_text_read_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LintersConfig {
    pub files: FilesLinterConfig,
    pub yaml: YamlLinterConfig,
    /// Independent, project-owned state key namespaces, keyed by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub state_keys: BTreeMap<String, StateKeysConfig>,
    /// Closed, project-owned identifier catalogs and their literal consumers.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub identifiers: BTreeMap<String, IdentifierConfig>,
    pub arch: ArchLinterConfig,
    pub unreal: UnrealLinterConfig,
}

impl LintersConfig {
    /// Stock factories call this when the YAML pack is disabled or compiled out.
    pub fn validate_without_yaml(&self) -> Result<()> {
        anyhow::ensure!(
            self.identifiers.is_empty(),
            "linters.identifiers requires a build with the YAML linter enabled"
        );
        anyhow::ensure!(
            self.state_keys.is_empty(),
            "linters.state_keys requires a build with the YAML linter enabled"
        );
        Ok(())
    }
}

/// Each namespace promises a complete catalog, including any external IDs.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdentifierConfig {
    pub catalog: IdentifierField,
    #[serde(default)]
    pub references: Vec<IdentifierReference>,
    #[serde(default)]
    pub calls: Vec<IdentifierCall>,
    /// Exact IDs supplied elsewhere, such as aliases or enabled extensions.
    #[serde(default)]
    pub external_ids: Vec<String>,
}

/// Select a named array, a JSON root array or a child array in each JSON parent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum IdentifierRecords {
    Named(String),
    Root {
        root: IdentifierRoot,
    },
    Nested {
        /// Literal key of the parent array. Omit for a root array.
        parents: Option<String>,
        /// Literal key of the required array in every parent object.
        children: String,
    },
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum IdentifierRoot {
    Array,
}

/// One string field at the root, or in each selected record.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdentifierField {
    /// Project-relative JSON or TOML file, without globs.
    pub path: String,
    pub records: Option<IdentifierRecords>,
    pub field: String,
}

/// One reference field per selected record. Catalog fields remain mandatory strings.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdentifierReference {
    pub path: String,
    pub records: Option<IdentifierRecords>,
    pub field: String,
    /// Skip absent fields only, not missing sources, malformed records or nulls.
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub shape: ReferenceShape,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReferenceShape {
    #[default]
    Scalar,
    List,
}

/// Direct module-level Python or JavaScript call with a literal first argument.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdentifierCall {
    pub path: String,
    pub function: String,
}

/// Bare or dotted function calls with a case-sensitive string key in the first argument.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateKeysConfig {
    /// Complete set of project-relative .py and .js files, without globs.
    pub sources: Vec<String>,
    /// Functions that test or retrieve keys.
    pub readers: Vec<String>,
    /// Functions that supply keys.
    pub writers: Vec<String>,
    /// Keys supplied by other systems, e.g. migrated saves.
    #[serde(default)]
    pub external_keys: Vec<String>,
}

/// Expected provenance and selected workspace file for editor package registrations.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackageRegistrations {
    /// Workspace-relative path using forward slashes.
    pub path: String,
    /// Exact editor build, not just a compatible release range.
    pub engine: String,
    /// Content revision independently supplied by the caller.
    pub revision: String,
}

/// Configuration for the Unreal Engine linter pack (`lintpile-unreal`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct UnrealLinterConfig {
    pub enabled: bool,
    /// Enable Unreal-dialect `.ini` parser and config hygiene rules.
    pub check_ini: bool,
    /// Enable `BuildGraph` XML semantic DAG validation.
    pub check_buildgraph: bool,
    /// Enable Unreal C++ GC, `UPROPERTY`/`TObjectPtr`, and incremental-cook checks.
    pub check_cpp_cook: bool,
    /// Enable pure-Rust header-only `.uasset`/`.umap` static package analysis.
    pub check_uasset: bool,
    /// Optional registrations for explicitly loaded plugins in the package import graph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_registrations: Option<PackageRegistrations>,
    /// Report editor-like package names in asset imports as hints, not evidence of runtime use.
    pub report_editor_imports: bool,
    /// Forbid unfixed `ObjectRedirector` assets left in Content/.
    pub forbid_object_redirectors: bool,
    /// Maximum bounded prefix bytes read per `.uasset`/`.umap` header (never reads bulk data).
    pub uasset_max_header_read_bytes: usize,
    /// Warn when a single `.uasset`/`.umap` pulls in more than this many hard package imports.
    pub uasset_max_hard_imports: usize,
    /// Dev/cheat `CVars` forbidden from being enabled in `Default*.ini` or `Shipping*.ini`.
    pub forbid_shipping_cvars: Vec<String>,
    /// Studio-fork macro & type aliases so rules understand custom engine wrappers.
    pub aliases: UnrealAliasesConfig,
}

impl UnrealLinterConfig {
    pub const DEFAULT_HEADER_BYTES: usize = 512 * 1024;
}

impl Default for UnrealLinterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            check_ini: true,
            check_buildgraph: true,
            check_cpp_cook: true,
            check_uasset: true,
            package_registrations: None,
            report_editor_imports: false,
            forbid_object_redirectors: true,
            uasset_max_header_read_bytes: Self::DEFAULT_HEADER_BYTES,
            uasset_max_hard_imports: 150,
            forbid_shipping_cvars: vec![
                "r.ForceDebugViewModes".to_string(),
                "p.Chaos.DebugDraw".to_string(),
                "s.AllowTestCommands".to_string(),
                "net.AllowCheats".to_string(),
                "AllowCheats".to_string(),
            ],
            aliases: UnrealAliasesConfig::default(),
        }
    }
}

/// Studio-fork macro and symbol extensions for `lintpile-unreal`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UnrealAliasesConfig {
    /// Property reflection macros recognized as GC-tracked (defaults to `["UPROPERTY"]`).
    pub property_macros: Vec<String>,
    /// Class/struct declaration macros whose members require GC tracking (`UCLASS`, `USTRUCT`).
    pub reflected_type_macros: Vec<String>,
}

impl Default for UnrealAliasesConfig {
    fn default() -> Self {
        Self {
            property_macros: vec!["UPROPERTY".to_string()],
            reflected_type_macros: vec!["UCLASS".to_string(), "USTRUCT".to_string()],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LineEndingStyle {
    #[default]
    Lf,
    Crlf,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct FilesLinterConfig {
    pub enabled: bool,
    pub line_ending: LineEndingStyle,
    pub forbid_bom: bool,
    pub require_final_newline: bool,
    pub forbid_trailing_whitespace: bool,
    pub check_utf8: bool,
    pub forbid_absolute_paths: bool,
    pub check_case_collisions: bool,
    /// Compare selected paths under Unicode NFC for targets that normalize names.
    pub check_nfc_collisions: bool,
    pub forbid_broken_symlinks: bool,
    /// Detect Unicode `BiDi` Trojan Source (CVE-2021-42574) and invisible Unicode Tag prompt injections.
    pub forbid_bidi_trojan_source: bool,
    /// Detect leftover VCS merge conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`).
    pub forbid_merge_conflicts: bool,
    /// Flag executable permission bits on non-script files (Unix).
    pub check_unexpected_executable: bool,
    pub max_path_length: usize,
    /// Optional maximum file size in bytes (e.g. catch large un-LFS'd binaries).
    pub max_file_size_bytes: Option<u64>,
}

impl Default for FilesLinterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            line_ending: LineEndingStyle::Lf,
            forbid_bom: true,
            require_final_newline: true,
            forbid_trailing_whitespace: true,
            check_utf8: true,
            forbid_absolute_paths: true,
            check_case_collisions: true,
            check_nfc_collisions: false,
            forbid_broken_symlinks: true,
            forbid_bidi_trojan_source: true,
            forbid_merge_conflicts: true,
            check_unexpected_executable: true,
            max_path_length: 220,
            max_file_size_bytes: Some(10 * 1024 * 1024),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct YamlLinterConfig {
    pub enabled: bool,
    /// Load built-in YAML rule packs embedded inside the binary (enables zero-file vendoring).
    pub use_builtins: bool,
    #[schemars(with = "Vec<String>")]
    pub rule_dirs: Vec<Utf8PathBuf>,
    /// Entries in `rule_dirs` that must be directories providing at least one rule.
    #[schemars(with = "Vec<String>")]
    pub required_rule_dirs: Vec<Utf8PathBuf>,
    /// If set, only these rule IDs may replace a definition from an earlier source.
    pub allowed_overrides: Option<Vec<String>>,
    /// Structural code-smell thresholds (advisory warnings/hints for humans and agents).
    pub smells: StructuralSmellsConfig,
}

impl Default for YamlLinterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            use_builtins: true,
            rule_dirs: vec![Utf8PathBuf::from("rules")],
            required_rule_dirs: Vec::new(),
            allowed_overrides: None,
            smells: StructuralSmellsConfig::default(),
        }
    }
}

/// Configurable thresholds for structural polyglot code smells (advisory by default).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StructuralSmellsConfig {
    pub enabled: bool,
    /// Advisory warning when a source file exceeds this line count.
    pub max_file_lines: usize,
    /// Advisory warning when a function/method exceeds this Cognitive Complexity score.
    pub max_cognitive_complexity: usize,
    /// Advisory warning when a class/struct/impl exceeds this many methods.
    pub max_class_methods: usize,
    /// Advisory warning when a JSON/YAML/TOML config exceeds this nesting depth.
    pub max_config_depth: usize,
    /// Advisory warning when a JSON/YAML/TOML config exceeds this total key count.
    pub max_config_keys: usize,
    /// Advisory warning when an `if`/`else if` chain compares the same variable against >= N string literals.
    pub min_stringly_branches: usize,
    /// Enable workspace-wide Winnowing copy-paste clone detection.
    pub detect_clones: bool,
    /// Minimum normalized token window size for Winnowing clone detection.
    pub clone_min_tokens: usize,
}

impl Default for StructuralSmellsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_file_lines: 1000,
            max_cognitive_complexity: 25,
            max_class_methods: 25,
            max_config_depth: 6,
            max_config_keys: 150,
            min_stringly_branches: 4,
            detect_clones: true,
            clone_min_tokens: 75,
        }
    }
}

/// Configuration for the cross-language architecture linter (`lintpile-arch`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ArchLinterConfig {
    pub enabled: bool,
    pub check_circular_dependencies: bool,
    /// Warn when Lakos Normalized Cumulative Component Dependency (`NCCD`) exceeds this threshold.
    pub max_nccd: Option<f64>,
    /// Warn when a stable module (`I <= 0.3`) depends on a much more unstable module (`I >= 0.8`).
    pub check_stable_dependencies: bool,
    pub boundaries: Vec<DependencyBoundary>,
    pub forbidden_imports: Vec<ForbiddenImportRule>,
}

impl Default for ArchLinterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            check_circular_dependencies: true,
            max_nccd: Some(2.0),
            check_stable_dependencies: false,
            boundaries: Vec::new(),
            forbidden_imports: Vec::new(),
        }
    }
}

/// Forbids a crate/module matching `from` from depending on any target in `forbid`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DependencyBoundary {
    pub from: String,
    pub forbid: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ImportMode {
    /// Match literal substrings on non-comment lines (the compatibility default).
    #[default]
    Literal,
    /// Match exact path components in Rust imports and qualified references.
    RustPath,
}

/// Forbids specific API/import tokens inside files matching `files` globs.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForbiddenImportRule {
    #[serde(default)]
    pub mode: ImportMode,
    #[serde(default)]
    pub name: Option<String>,
    pub files: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    pub patterns: Vec<String>,
    pub message: String,
    #[serde(default)]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[default]
    Human,
    Agent,
    Sarif,
    Json,
    Github,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    pub format: OutputFormat,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TelemetryConfig {
    pub enabled: bool,
    #[schemars(with = "Option<String>")]
    pub jsonl_path: Option<Utf8PathBuf>,
}

impl TelemetryConfig {
    /// The JSONL destination to preflight and append to, relative to the invocation directory.
    pub fn enabled_sink(&self) -> Option<&Utf8Path> {
        self.jsonl_path.as_deref().filter(|_| self.enabled)
    }
}

impl LintpileConfig {
    pub const FILE_NAME: &'static str = "lintpile.toml";

    /// Loads `lintpile.toml` from `explicit_path` if provided, or searches upward from `start_dir`.
    /// Resolves any `extends = [...]` presets or base TOML files recursively.
    pub fn load(
        start_dir: &Utf8Path,
        explicit_path: Option<&Utf8Path>,
    ) -> Result<(Self, Option<Utf8PathBuf>)> {
        let found = if let Some(path) = explicit_path {
            Some(start_dir.join(path))
        } else {
            let mut current = Some(start_dir);
            let mut located = None;
            while let Some(dir) = current {
                let candidate = dir.join(Self::FILE_NAME);
                if candidate.is_file() {
                    located = Some(candidate);
                    break;
                }
                current = dir.parent();
            }
            located
        };

        let Some(cfg_path) = found else {
            return Ok((Self::default(), None));
        };

        let cfg = Self::load_from(&cfg_path, |path| {
            let canonical = path
                .canonicalize_utf8()
                .with_context(|| format!("cannot resolve config {path}"))?;
            let raw = fs::read_to_string(path)
                .with_context(|| format!("failed to read config file `{path}`"))?;
            Ok((canonical, raw))
        })?;
        Ok((cfg, Some(cfg_path)))
    }

    /// Resolve the entire extends chain through one source, including cycle detection.
    /// The reader returns a stable path identity and the TOML text.
    pub fn load_from(
        path: &Utf8Path,
        read: impl Fn(&Utf8Path) -> Result<(Utf8PathBuf, String)>,
    ) -> Result<Self> {
        let mut sources = ConfigSources::default();
        let mut config: Self = load_merged_toml(path, &mut HashSet::new(), &read, &mut sources)?
            .try_into()
            .with_context(|| format!("failed to deserialize merged config from `{path}`"))?;
        config.rule_sources = sources.rules;
        config.config_files = sources.files;
        Ok(config)
    }

    /// Resolves effective severity for a rule (`None` means disabled).
    pub fn effective_severity(&self, rule_id: &str, default: Severity) -> Option<Severity> {
        if let Some(override_sev) = self
            .rules
            .get(rule_id)
            .or_else(|| self.rule_tags.resolved.get(rule_id))
        {
            return override_sev.to_severity();
        }
        Some(default)
    }

    /// Returns a stable blake3 hash of this configuration for incremental cache invalidation.
    pub fn cache_fingerprint(&self) -> String {
        // Custom packs can expose different tags under the same cache key.
        let serialized = if self.rule_tags.resolved.is_empty() {
            serde_json::to_vec(self)
        } else {
            serde_json::to_vec(&(self, &self.rule_tags.resolved))
        }
        .unwrap_or_default();
        blake3::hash(&serialized).to_hex()[..16].to_string()
    }

    /// Generates a JSON Schema for `lintpile.toml`.
    pub fn json_schema_pretty() -> Result<String> {
        let schema = schemars::schema_for!(LintpileConfig);
        Ok(serde_json::to_string_pretty(&schema)?)
    }
}

#[derive(Default)]
struct ConfigSources {
    rules: BTreeMap<String, Utf8PathBuf>,
    files: BTreeSet<Utf8PathBuf>,
}

fn load_merged_toml(
    path: &Utf8Path,
    visited: &mut HashSet<Utf8PathBuf>,
    read: &dyn Fn(&Utf8Path) -> Result<(Utf8PathBuf, String)>,
    sources: &mut ConfigSources,
) -> Result<toml::Value> {
    let (canonical, raw) = read(path)?;
    if !visited.insert(canonical.clone()) {
        bail!("circular `extends` reference involving `{path}`");
    }
    let child: toml::Value =
        toml::from_str(&raw).with_context(|| format!("failed to parse config file `{path}`"))?;

    let mut base = toml::Value::Table(toml::map::Map::new());
    if let Some(extends) = child.get("extends").and_then(toml::Value::as_array) {
        let base_dir = path.parent().unwrap_or_else(|| Utf8Path::new("."));
        for item in extends {
            let Some(spec) = item.as_str() else { continue };
            let parent_val = if let Some(preset_name) = spec.strip_prefix("preset:") {
                builtin_preset_toml(preset_name)?
            } else {
                let target = base_dir.join(spec);
                load_merged_toml(&target, visited, read, sources)?
            };
            merge_config(&mut base, parent_val, path)?;
        }
    }

    // Record in merge order, using the same reader for disk and staged policy.
    if let Some(rules) = child.get("rules").and_then(toml::Value::as_table) {
        for id in rules.keys() {
            sources.rules.insert(id.clone(), path.to_owned());
        }
    }
    merge_config(&mut base, child, path)?;
    visited.remove(&canonical);
    sources.files.insert(canonical);
    Ok(base)
}

fn builtin_preset_toml(name: &str) -> Result<toml::Value> {
    let src = match name {
        "files-strict" => {
            r#"
[linters.files]
enabled = true
line_ending = "lf"
forbid_bom = true
require_final_newline = true
forbid_trailing_whitespace = true
forbid_absolute_paths = true
forbid_bidi_trojan_source = true
forbid_merge_conflicts = true
check_case_collisions = true
"#
        }
        "ai-smells-advisory" => {
            r#"
[policy]
fail_on_severity = "error"
fail_on_categories = ["correctness", "security", "hygiene", "architecture", "performance"]
min_fail_confidence = "high"

[linters.yaml]
enabled = true
use_builtins = true
"#
        }
        "unreal-5" => {
            r#"
[targets]
cpp = "20"
unreal = "5.5"

[linters.files]
max_path_length = 160

[linters.unreal]
enabled = true
"#
        }
        other => bail!(
            "unknown built-in preset `preset:{other}` (available: `files-strict`, `ai-smells-advisory`, `unreal-5`)"
        ),
    };
    Ok(toml::from_str(src)?)
}

// Target gates compare ASCII case-insensitively. Resolve aliases while layer
// order is known and keep the winning spelling for `lintpile context`.
fn merge_config(base: &mut toml::Value, layer: toml::Value, path: &Utf8Path) -> Result<()> {
    if let Some(targets) = layer.get("targets").and_then(toml::Value::as_table) {
        let mut names = BTreeMap::new();
        for key in targets.keys() {
            if let Some(previous) = names.insert(key.to_ascii_lowercase(), key) {
                bail!("ambiguous [targets] in `{path}`: {previous:?} and {key:?} name the same target; keep only one");
            }
        }
        if let Some(inherited) = base.get_mut("targets").and_then(toml::Value::as_table_mut) {
            inherited.retain(|key, _| !names.contains_key(&key.to_ascii_lowercase()));
        }
    }
    merge_toml_values(base, layer);
    Ok(())
}

fn merge_toml_values(base: &mut toml::Value, overlay: toml::Value) {
    match (base, overlay) {
        (toml::Value::Table(base_map), toml::Value::Table(overlay_map)) => {
            for (k, v) in overlay_map {
                if let Some(existing) = base_map.get_mut(&k) {
                    merge_toml_values(existing, v);
                } else {
                    base_map.insert(k, v);
                }
            }
        }
        (base_slot, overlay_val) => {
            *base_slot = overlay_val;
        }
    }
}
