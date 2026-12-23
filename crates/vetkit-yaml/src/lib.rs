pub mod clones;
pub mod structural;

use std::collections::BTreeMap;
use std::fs;

use aho_corasick::AhoCorasick;
use anyhow::{Context, Result};
use ast_grep_config::{from_yaml_string, GlobalRules, RuleConfig, Severity as SgSeverity};
use ast_grep_core::Language;
use ast_grep_language::{LanguageExt, SupportLang};
use camino::{Utf8Path, Utf8PathBuf};
use serde::Deserialize;
use tracing::{debug, warn};
use vetkit_core::{
    collect_files_recursive, targets_satisfy, Confidence, Diagnostic, FileContext, Fix, FixSafety,
    Hint, Linter, Location, PathFilter, RuleCategory, RuleMetadata, Severity, Span, TextEdit,
    VetkitConfig, WorkspaceContext,
};

pub const LINTER_NAME: &str = "yaml";
pub const RULE_AI_PLACEHOLDER_COMMENT: &str = "smells/ai-placeholder-comment";

/// Built-in YAML rule packs embedded directly into the binary so a single vendored executable
/// works in Perforce/CI with zero external rule files on disk.
const BUILTIN_RULE_FILES: &[(&str, &str)] = &[
    (
        "ai-smells/rust-smells.yaml",
        include_str!("../../../rules/ai-smells/rust-smells.yaml"),
    ),
    (
        "ai-smells/cpp-smells.yaml",
        include_str!("../../../rules/ai-smells/cpp-smells.yaml"),
    ),
    (
        "ai-smells/csharp-smells.yaml",
        include_str!("../../../rules/ai-smells/csharp-smells.yaml"),
    ),
    (
        "ai-smells/python-smells.yaml",
        include_str!("../../../rules/ai-smells/python-smells.yaml"),
    ),
    (
        "ai-smells/ts-smells.yaml",
        include_str!("../../../rules/ai-smells/ts-smells.yaml"),
    ),
    (
        "ai-smells/bash-smells.yaml",
        include_str!("../../../rules/ai-smells/bash-smells.yaml"),
    ),
    (
        "ai-smells/lua-smells.yaml",
        include_str!("../../../rules/ai-smells/lua-smells.yaml"),
    ),
];

/// Common AI-generated code omission/truncation markers that accidentally get pasted into commits.
const AI_PLACEHOLDER_PHRASES: &[&str] = &[
    "... existing code ...",
    "... rest of code ...",
    "... rest of implementation ...",
    "... rest of file ...",
    "... unchanged ...",
    "... omitted ...",
    "... remaining code ...",
];

/// Optional vetkit-specific metadata block inside any YAML structural rule file.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct VetkitRuleExt {
    pub safety: Option<FixSafety>,
    pub category: Option<RuleCategory>,
    pub confidence: Option<Confidence>,
    pub tags: Vec<String>,
    /// Target language/engine version requirements (e.g. `{ python: ">=3.8", unreal: ">=5.4" }`).
    pub requires: BTreeMap<String, String>,
    /// Optional literal trigger strings for fast Aho-Corasick pre-filtering before AST matching.
    pub triggers: Vec<String>,
    pub hint: Option<Hint>,
}

/// Companion header deserialized alongside `ast-grep-config` so vetkit-specific metadata
/// (fix safety tier, category, confidence, version gates, hints) works cleanly in YAML rules.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RuleExtEnvelope {
    id: String,
    vetkit: Option<VetkitRuleExt>,
    files: Vec<String>,
    ignores: Vec<String>,
}

struct CompiledYamlRule {
    config: RuleConfig<SupportLang>,
    ext: VetkitRuleExt,
    path_filter: PathFilter,
    /// Optional Aho-Corasick pre-filter; if `Some`, the file must contain at least one trigger.
    prefilter: Option<AhoCorasick>,
}

/// Checks whether a `tree-sitter`-supported file contains any parse/syntax `ERROR` nodes.
/// Used for metamorphic post-fix parse validity testing (`fix` must never introduce syntax errors).
pub fn file_has_syntax_errors(rel_path: &Utf8Path, text: &str) -> Option<bool> {
    let lang = SupportLang::from_path(rel_path.as_std_path())?;
    let grep = lang.ast_grep(text);
    Some(node_has_error(&grep.root()))
}

fn node_has_error(
    node: &ast_grep_core::Node<'_, ast_grep_core::tree_sitter::StrDoc<SupportLang>>,
) -> bool {
    if node.is_error() || node.kind() == "ERROR" {
        return true;
    }
    node.children().any(|c| node_has_error(&c))
}

/// Declarative structural rule engine powered by `ast-grep-core` + `ast-grep-config` + `tree-sitter`,
/// plus polyglot structural smells (Cognitive Complexity, God Class, Complex Config, Stringly-Typed
/// Branching, and Winnowing clone detection).
pub struct YamlRuleLinter {
    rules: Vec<CompiledYamlRule>,
}

impl YamlRuleLinter {
    /// Loads embedded built-in YAML rules (when `use_builtins` is true) plus any on-disk `.yaml`/`.yml`
    /// rules from `rule_dirs`. On-disk rules with the same `id` cleanly override embedded built-ins.
    pub fn load_with_builtins(
        root: &Utf8Path,
        use_builtins: bool,
        rule_dirs: &[Utf8PathBuf],
    ) -> Result<Self> {
        let globals = GlobalRules::default();
        let mut by_id: BTreeMap<String, CompiledYamlRule> = BTreeMap::new();

        if use_builtins {
            for (name, content) in BUILTIN_RULE_FILES {
                let loaded = parse_yaml_rule_file(content, &globals)
                    .with_context(|| format!("failed to parse embedded built-in rule `{name}`"))?;
                for rule in loaded {
                    by_id.insert(rule.config.id.clone(), rule);
                }
            }
        }

        for dir in rule_dirs {
            let abs_dir = if dir.is_absolute() {
                dir.clone()
            } else {
                root.join(dir)
            };
            if !abs_dir.exists() {
                debug!(dir = %abs_dir, "YAML rule directory does not exist; skipping");
                continue;
            }
            let mut yaml_files = Vec::new();
            collect_files_recursive(
                abs_dir.as_std_path(),
                &|path| {
                    path.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml")
                        })
                },
                &mut yaml_files,
            )?;
            yaml_files.sort();

            for file_path in yaml_files {
                let raw = fs::read_to_string(&file_path).with_context(|| {
                    format!("failed to read YAML rule file `{}`", file_path.display())
                })?;
                let loaded = parse_yaml_rule_file(&raw, &globals).with_context(|| {
                    format!("failed to parse YAML rule file `{}`", file_path.display())
                })?;
                for rule in loaded {
                    by_id.insert(rule.config.id.clone(), rule);
                }
            }
        }

        Ok(Self {
            rules: by_id.into_values().collect(),
        })
    }

    /// Loads only on-disk `.yaml` / `.yml` rule files recursively from `rule_dirs`.
    pub fn load_from_dirs(root: &Utf8Path, rule_dirs: &[Utf8PathBuf]) -> Result<Self> {
        Self::load_with_builtins(root, false, rule_dirs)
    }

    /// Compiles YAML rules directly from an in-memory string (handy for unit tests).
    pub fn from_yaml_str(yaml: &str) -> Result<Self> {
        let globals = GlobalRules::default();
        let rules = parse_yaml_rule_file(yaml, &globals)?;
        Ok(Self { rules })
    }
}

fn parse_yaml_rule_file(raw: &str, globals: &GlobalRules) -> Result<Vec<CompiledYamlRule>> {
    let mut ext_by_id = std::collections::HashMap::new();
    let mut cleaned_docs = Vec::new();

    for doc in serde_yaml::Deserializer::from_str(raw) {
        let mut value =
            serde_yaml::Value::deserialize(doc).context("invalid YAML syntax in rule file")?;
        if value.is_null() {
            continue;
        }
        if value.is_mapping() {
            let env = RuleExtEnvelope::deserialize(&value).unwrap_or_default();
            if !env.id.is_empty() {
                ext_by_id.insert(env.id.clone(), env);
            }
            if let Some(map) = value.as_mapping_mut() {
                map.remove(serde_yaml::Value::String("vetkit".to_string()));
            }
        }
        cleaned_docs.push(serde_yaml::to_string(&value)?);
    }

    if cleaned_docs.is_empty() {
        return Ok(Vec::new());
    }

    let cleaned_yaml = cleaned_docs.join("\n---\n");
    let sg_rules = from_yaml_string::<SupportLang>(&cleaned_yaml, globals)
        .map_err(|e| anyhow::anyhow!("ast-grep YAML rule error: {e:?}"))?;

    let mut out = Vec::with_capacity(sg_rules.len());
    for cfg in sg_rules {
        let env = ext_by_id.remove(&cfg.id).unwrap_or_default();
        let path_filter = PathFilter::compile(&env.files, &env.ignores)?;
        let ext = env.vetkit.unwrap_or_default();
        let prefilter = if ext.triggers.is_empty() {
            None
        } else {
            AhoCorasick::new(&ext.triggers).ok()
        };
        out.push(CompiledYamlRule {
            config: cfg,
            ext,
            path_filter,
            prefilter,
        });
    }
    Ok(out)
}

fn map_sg_severity(sev: &SgSeverity) -> Severity {
    match sev {
        SgSeverity::Error => Severity::Error,
        SgSeverity::Warning => Severity::Warning,
        SgSeverity::Info => Severity::Info,
        SgSeverity::Hint | SgSeverity::Off => Severity::Hint,
    }
}

impl CompiledYamlRule {
    fn matches_path(&self, rel_path: &Utf8Path) -> bool {
        self.path_filter.matches(rel_path)
    }

    fn passes_prefilter(&self, text: &str) -> bool {
        self.prefilter.as_ref().is_none_or(|ac| ac.is_match(text))
    }
}

/// Scans comment lines across all source/script languages (including PowerShell, `AngelScript`,
/// C++, C#, Python, Rust, TS, Lua, Bash) for accidentally pasted AI truncation placeholders.
fn check_ai_placeholder_comments(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    if ctx
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return;
    }
    let Some(text) = ctx.text() else {
        return;
    };
    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();
        let is_comment = trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("--")
            || trimmed.starts_with("/*");
        if is_comment {
            let lower = line.to_ascii_lowercase();
            for phrase in AI_PLACEHOLDER_PHRASES {
                if let Some(pos) = lower.find(phrase) {
                    let span = Span::new(offset + pos, offset + pos + phrase.len());
                    let loc = Location::file(ctx.rel_path.clone())
                        .with_span(span, ctx.line_col(span.start));
                    diags.push(
                        Diagnostic::new(
                            RULE_AI_PLACEHOLDER_COMMENT,
                            LINTER_NAME,
                            Severity::Error,
                            format!(
                                "AI placeholder omission comment `{phrase}` found in source file"
                            ),
                            loc,
                        )
                        .with_category(RuleCategory::Correctness)
                        .with_confidence(Confidence::High)
                        .with_context_fingerprint(line)
                        .with_hint(
                            Hint::new("Restore the omitted code or remove the AI truncation placeholder comment.")
                                .with_steps([
                                    "Check git/VCS diff to ensure existing code was not accidentally deleted.",
                                    "Replace the placeholder comment with complete, working code.",
                                ]),
                        ),
                    );
                    break;
                }
            }
        }
        offset += raw_line.len();
    }
}

impl Linter for YamlRuleLinter {
    fn name(&self) -> &str {
        LINTER_NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        let mut out: Vec<RuleMetadata> = self
            .rules
            .iter()
            .map(|r| {
                let mut tags = r.ext.tags.clone();
                tags.push("yaml".to_string());
                tags.push(format!("lang:{}", r.config.language));
                RuleMetadata {
                    id: r.config.id.clone(),
                    linter: LINTER_NAME.to_string(),
                    name: r.config.id.clone(),
                    description: r.config.message.clone(),
                    default_severity: map_sg_severity(&r.config.severity),
                    category: r.ext.category.unwrap_or(RuleCategory::Smell),
                    confidence: r.ext.confidence.unwrap_or(Confidence::High),
                    fixable: !r.config.fixer.is_empty(),
                    tags,
                    requires: r.ext.requires.clone(),
                    docs_url: r.config.url.clone(),
                }
            })
            .collect();

        out.push(RuleMetadata {
            id: RULE_AI_PLACEHOLDER_COMMENT.to_string(),
            linter: LINTER_NAME.to_string(),
            name: "Forbid AI truncation/omission placeholder comments".to_string(),
            description: "Detects AI-generated omission comments like `// ... existing code ...` across all languages (including PowerShell & AngelScript).".to_string(),
            default_severity: Severity::Error,
            category: RuleCategory::Correctness,
            confidence: Confidence::High,
            fixable: false,
            tags: vec!["ai-smells".into(), "multi-language".into(), "completeness".into()],
            requires: BTreeMap::new(),
            docs_url: None,
        });

        out.extend(structural::structural_rule_metadata());
        out.push(clones::clone_rule_metadata());
        out
    }

    fn check_file(&self, ctx: &FileContext, config: &VetkitConfig) -> Vec<Diagnostic> {
        if !config.linters.yaml.enabled || ctx.is_binary {
            return Vec::new();
        }
        let Some(text) = ctx.text() else {
            return Vec::new();
        };

        let mut diagnostics = Vec::new();
        check_ai_placeholder_comments(ctx, &mut diagnostics);
        structural::check_file_and_config_smells(
            ctx,
            &config.linters.yaml.smells,
            &mut diagnostics,
        );

        let Some(lang) = SupportLang::from_path(ctx.rel_path.as_std_path()) else {
            return diagnostics;
        };

        // Version-gate rules via `[targets]` AND run Aho-Corasick pre-filter before AST parse!
        let matching_rules: Vec<&CompiledYamlRule> = self
            .rules
            .iter()
            .filter(|r| {
                r.config.language == lang
                    && r.config.severity != SgSeverity::Off
                    && targets_satisfy(&config.targets, &r.ext.requires)
                    && r.matches_path(&ctx.rel_path)
                    && r.passes_prefilter(text)
            })
            .collect();

        let run_cst_smells = config.linters.yaml.smells.enabled
            && !matches!(
                lang,
                SupportLang::Json | SupportLang::Yaml | SupportLang::Html | SupportLang::Css
            );

        if matching_rules.is_empty() && !run_cst_smells {
            return diagnostics;
        }

        // Parse the file AST exactly once for all YAML rules & CST smells targeting this language.
        let grep = {
            let _parse = tracing::info_span!("vetkit::ast_parse", lang = %lang).entered();
            lang.ast_grep(text)
        };

        if run_cst_smells {
            structural::check_cst_smells(ctx, &grep, &config.linters.yaml.smells, &mut diagnostics);
        }

        let root = grep.root();
        for compiled in matching_rules {
            run_single_yaml_rule(ctx, &root, compiled, &mut diagnostics);
        }

        diagnostics
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, config: &VetkitConfig) -> Vec<Diagnostic> {
        if !config.linters.yaml.enabled {
            return Vec::new();
        }
        clones::detect_workspace_clones(ctx, &config.linters.yaml.smells)
    }
}

fn run_single_yaml_rule(
    ctx: &FileContext,
    root: &ast_grep_core::Node<'_, ast_grep_core::tree_sitter::StrDoc<SupportLang>>,
    compiled: &CompiledYamlRule,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let rule = &compiled.config;
    let _rspan = tracing::debug_span!("vetkit::yaml_rule", rule = %rule.id).entered();
    let severity = map_sg_severity(&rule.severity);
    let category = compiled.ext.category.unwrap_or(RuleCategory::Smell);
    let confidence = compiled.ext.confidence.unwrap_or(Confidence::High);

    for matched in root.find_all(&rule.matcher) {
        let range = matched.range();
        let span = Span::new(range.start, range.end);
        let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));

        let mut diag = Diagnostic::new(
            rule.id.clone(),
            LINTER_NAME,
            severity,
            rule.get_message(&matched),
            loc,
        )
        .with_category(category)
        .with_confidence(confidence);

        if let Some(snippet) = ctx.snippet(span) {
            diag = diag.with_context_fingerprint(snippet);
        }
        if let Some(fix) = build_yaml_fix(rule, &matched, compiled.ext.safety) {
            diag = diag.with_fix(fix);
        }
        if let Some(hint) = &compiled.ext.hint {
            diag = diag.with_hint(hint.clone());
        } else if let Some(note) = &rule.note {
            diag = diag.with_hint(Hint::new(note.clone()));
        }
        diagnostics.push(diag);
    }
}

fn build_yaml_fix(
    rule: &RuleConfig<SupportLang>,
    matched: &ast_grep_core::NodeMatch<'_, ast_grep_core::tree_sitter::StrDoc<SupportLang>>,
    safety: Option<FixSafety>,
) -> Option<Fix> {
    if rule.fixer.is_empty() {
        return None;
    }
    let edits: Vec<TextEdit> = rule
        .fixer
        .iter()
        .map(|fixer| {
            let edit = matched.make_edit(&rule.matcher, fixer);
            let replacement = String::from_utf8(edit.inserted_text).unwrap_or_else(|e| {
                warn!(rule = %rule.id, "non-utf8 fix replacement: {e}");
                String::new()
            });
            TextEdit {
                span: Span::new(edit.position, edit.position + edit.deleted_length),
                replacement,
            }
        })
        .collect();
    Some(Fix {
        message: format!("Apply structural rewrite for `{}`", rule.id),
        safety: safety.unwrap_or(FixSafety::Unsafe),
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_and_autofixes_rust_dbg_macro_from_yaml() {
        let yaml = r"
id: smells/rust-dbg-macro
language: Rust
severity: warning
message: Avoid leaving `dbg!()` macros in committed code
rule:
  pattern: dbg!($$$EXPR)
fix: $$$EXPR
vetkit:
  safety: safe
  category: smell
  triggers: ['dbg!']
  tags: [ai-smells, rust]
  hint:
    message: Use structured `tracing::debug!` instead of `dbg!`.
";
        let linter = YamlRuleLinter::from_yaml_str(yaml).expect("parse yaml rule");
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("src/demo.rs"),
            Utf8PathBuf::from("src/demo.rs"),
            b"fn main() { let x = dbg!(42); }\n".to_vec(),
        );
        let diags = linter.check_file(&ctx, &VetkitConfig::default());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].rule_id, "smells/rust-dbg-macro");
        let fix = diags[0].fix.as_ref().expect("fix present");
        assert_eq!(fix.safety, FixSafety::Safe);
        assert_eq!(fix.edits[0].replacement, "42");
        assert!(diags[0].hint.is_some());
    }

    #[test]
    fn embedded_builtin_rules_load_without_disk_files() {
        let linter = YamlRuleLinter::load_with_builtins(Utf8Path::new("."), true, &[])
            .expect("embedded builtins load cleanly");
        assert!(linter.rules().len() >= 15);
    }

    #[test]
    fn detects_cognitive_complexity_and_stringly_typed_branching() {
        let src = r#"
function dispatch(state: string, a: boolean, b: boolean, c: boolean) {
  if (state === "idle") {
    if (a) {
      for (let i = 0; i < 3; i++) {
        if (b && c) {
          console.warn(i);
        }
      }
    }
  } else if (state === "run") {
    return 1;
  } else if (state === "jump") {
    return 2;
  } else if (state === "dead") {
    return 3;
  }
  return 0;
}
"#;
        let linter = YamlRuleLinter::from_yaml_str("").unwrap();
        let mut cfg = VetkitConfig::default();
        cfg.linters.yaml.smells.max_cognitive_complexity = 5;
        cfg.linters.yaml.smells.min_stringly_branches = 4;
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("src/state.ts"),
            Utf8PathBuf::from("src/state.ts"),
            src.as_bytes().to_vec(),
        );
        let diags = linter.check_file(&ctx, &cfg);
        assert!(diags
            .iter()
            .any(|d| d.rule_id == structural::RULE_COGNITIVE_COMPLEXITY));
        assert!(diags
            .iter()
            .any(|d| d.rule_id == structural::RULE_STRINGLY_TYPED_BRANCHING));
    }
}
