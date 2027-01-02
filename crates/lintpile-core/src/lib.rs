pub mod authoring;
pub mod baseline;
pub mod common_actions;
pub mod condition;
pub mod config;
pub mod constraints;
pub mod coverage;
pub mod diagnostic;
pub mod distinctions;
pub mod effects;
pub mod exits;
pub mod file_id;
pub mod first_use;
pub mod fs;
pub mod graph;
pub mod grounded;
mod input_gaps;
pub mod json;
pub mod observation;
pub mod package;
pub mod projection;
pub mod protocol;
pub mod provider;
pub mod records;
pub mod rule;
pub mod rule_sources;
pub mod script;
mod source;
pub mod suppression;
pub mod symbols;
pub mod syntax;
pub mod values;
pub mod version;
pub mod writeback;

pub use authoring::{Rule, RuleContext};
pub use baseline::Baseline;
pub use config::{
    ArchLinterConfig, DependencyBoundary, FilesLinterConfig, ForbiddenImportRule, ImportMode,
    LineEndingStyle, LintersConfig, LintpileConfig, OutputConfig, OutputFormat, PolicyConfig,
    RuleSeverityOverride, StructuralSmellsConfig, TelemetryConfig, UnrealAliasesConfig,
    UnrealLinterConfig, VcsSetting, WorkspaceConfig, YamlLinterConfig,
};
pub use diagnostic::{
    Confidence, Diagnostic, Fix, FixSafety, FixWithheld, Hint, LineCol, LineIndex, Location,
    RelatedLocation, RuleCategory, Severity, Span, TextEdit,
};
pub use fs::{
    collect_files_recursive, FileMetadata, MemoryReadOnlyFs, OsReadOnlyFs, PathFilter, ReadOnlyFs,
};
pub use input_gaps::InputGaps;
pub use rule::{
    FileContext, FileGap, FileInput, GraphInput, Inventory, Linter, RuleAudit, RuleMaturity,
    RuleMetadata, SnapshotFiles, WorkspaceAnalysis, WorkspaceContext, WorkspaceFileSummary,
    WorkspacePass,
};
pub use source::SourceSlice;
pub use suppression::SuppressionIndex;
pub use version::{targets_satisfy, version_satisfies};
