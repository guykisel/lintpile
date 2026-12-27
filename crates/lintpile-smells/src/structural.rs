mod dispatch;
use std::collections::{BTreeMap, BTreeSet};

use ast_grep_core::tree_sitter::StrDoc;
use ast_grep_core::{AstGrep, Node};
use ast_grep_language::SupportLang;
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, RuleMetadata, Severity,
    Span, StructuralSmellsConfig,
};

use crate::LINTER_NAME;

pub const RULE_FILE_TOO_LARGE: &str = "smells/file-too-large";
pub const RULE_COGNITIVE_COMPLEXITY: &str = "smells/cognitive-complexity";
pub const RULE_GOD_CLASS: &str = "smells/god-class";
pub const RULE_COMPLEX_CONFIG: &str = "smells/complex-config";
pub const RULE_STRINGLY_TYPED_BRANCHING: &str = "smells/stringly-typed-branching";
const RULE_SIMILAR_NAMES: &str = "smells/similar-function-names";

pub fn structural_rule_metadata() -> Vec<RuleMetadata> {
    vec![
        smell_meta(
            RULE_SIMILAR_NAMES,
            "Possible typo in sibling function names",
            "Reports long sibling names separated by one transposition or an extra interior letter.",
            Severity::Hint,
            Confidence::Low,
            &["smells", "naming", "multi-language"],
        ),
        smell_meta(
            RULE_FILE_TOO_LARGE,
            "Oversized source file",
            "Advisory warning when a source file exceeds the configured line-count threshold.",
            Severity::Warning,
            Confidence::Medium,
            &["smells", "maintainability", "multi-language"],
        ),
        smell_meta(
            RULE_COGNITIVE_COMPLEXITY,
            "High cognitive complexity function",
            "Measures Sonar-style nesting-weighted Cognitive Complexity on functions/methods across languages.",
            Severity::Warning,
            Confidence::High,
            &["smells", "complexity", "multi-language"],
        ),
        smell_meta(
            RULE_GOD_CLASS,
            "God class / overly large type",
            "Flags classes, structs, or impl blocks with an excessive number of methods indicating low cohesion.",
            Severity::Warning,
            Confidence::Medium,
            &["smells", "architecture", "maintainability", "multi-language"],
        ),
        smell_meta(
            RULE_COMPLEX_CONFIG,
            "Overly complex configuration file",
            "Flags JSON, YAML, or TOML settings files with excessive nesting depth or key count.",
            Severity::Warning,
            Confidence::Medium,
            &["smells", "config", "maintainability"],
        ),
        smell_meta(
            RULE_STRINGLY_TYPED_BRANCHING,
            "Stringly-typed branching instead of enum/constants",
            "Detects chained `if`/`else if`/`elif` branches comparing the same expression against multiple string literals.",
            Severity::Hint,
            Confidence::Medium,
            &["smells", "types", "idiomatic", "multi-language"],
        ),
    ]
}

fn smell_meta(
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
        category: RuleCategory::Smell,
        confidence,
        fixable: false,
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        requires: BTreeMap::new(),
        docs_url: None,
    }
}

/// Runs file-size and structured config complexity checks (no tree-sitter required).
pub fn check_file_and_config_smells(
    ctx: &FileContext,
    cfg: &StructuralSmellsConfig,
    diags: &mut Vec<Diagnostic>,
) {
    if !cfg.enabled {
        return;
    }
    let Some(text) = ctx.text() else { return };

    // 1. Oversized source/script file check (skip lockfiles and docs)
    let is_lock_or_doc = ctx.rel_path.file_name().is_some_and(|n| {
        n.eq_ignore_ascii_case("Cargo.lock")
            || n.eq_ignore_ascii_case("package-lock.json")
            || n.eq_ignore_ascii_case("yarn.lock")
            || n.eq_ignore_ascii_case("pnpm-lock.yaml")
    }) || ctx
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));

    if !is_lock_or_doc {
        // rule-source: smells/file-too-large limit
        let line_count = text.lines().count();
        if line_count > cfg.max_file_lines {
            diags.push(
                Diagnostic::new(
                    RULE_FILE_TOO_LARGE,
                    LINTER_NAME,
                    Severity::Warning,
                    format!(
                        "file has {line_count} lines (exceeds advisory threshold of {})",
                        cfg.max_file_lines
                    ),
                    Location::file(ctx.rel_path.clone()),
                )
                .with_category(RuleCategory::Smell)
                .with_confidence(Confidence::Medium)
                .with_hint(
                    Hint::new("Consider splitting this file into cohesive, single-responsibility modules.")
                        .with_steps([
                            "Group related types/helpers into dedicated submodules.",
                            "Keep public API re-exports concise at the module boundary.",
                        ]),
                ),
            );
        }
    }

    // 2. Overly complex JSON/YAML/TOML config files
    if let Some(ext) = ctx.extension() {
        let ext_lower = ext.to_ascii_lowercase();
        // rule-source: smells/complex-config metric
        let metrics = match ext_lower.as_str() {
            "json" => serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .map(|v| json_complexity(&v)),
            "toml" => toml::from_str::<toml::Value>(text)
                .ok()
                .map(|v| toml_complexity(&v)),
            "yaml" | "yml" => serde_yaml::from_str::<serde_yaml::Value>(text)
                .ok()
                .map(|v| yaml_complexity(&v)),
            _ => None,
        };

        if let Some((max_depth, total_keys)) = metrics
            && (max_depth > cfg.max_config_depth || total_keys > cfg.max_config_keys)
        {
            diags.push(
                    Diagnostic::new(
                        RULE_COMPLEX_CONFIG,
                        LINTER_NAME,
                        Severity::Warning,
                        format!(
                            "configuration file is overly complex (nesting depth {max_depth}, {total_keys} keys; limits: depth {}, keys {})",
                            cfg.max_config_depth, cfg.max_config_keys
                        ),
                        Location::file(ctx.rel_path.clone()),
                    )
                    .with_category(RuleCategory::Smell)
                    .with_confidence(Confidence::Medium)
                    .with_hint(
                        Hint::new("Split monolithic or deeply nested configuration files by domain or environment and compose them via `extends`/includes.")
                            .with_steps([
                                "Flatten deeply nested tables where possible.",
                                "Extract per-environment or per-subsystem sections into separate files.",
                            ]),
                    ),
                );
        }
    }
}

/// Runs polyglot CST structural smell checks (Cognitive Complexity, God Class, Stringly-Typed Branching)
/// using an already-parsed `AstGrep` tree.
pub fn check_cst_smells(
    ctx: &FileContext,
    grep: &AstGrep<StrDoc<SupportLang>>,
    cfg: &StructuralSmellsConfig,
    diags: &mut Vec<Diagnostic>,
) {
    if !cfg.enabled {
        return;
    }
    // Generated headers can produce very deep trees even with flat-looking
    // source. Use ast-grep's cursor, not one Rust call frame per syntax node.
    for node in grep.root().dfs() {
        check_node(ctx, &node, cfg, diags);
    }
}

fn preview_span(node: &Node<'_, StrDoc<SupportLang>>) -> Span {
    let start = node.range().start;
    Span::new(start, start + node.text().floor_char_boundary(60))
}

fn check_node(
    ctx: &FileContext,
    node: &Node<'_, StrDoc<SupportLang>>,
    cfg: &StructuralSmellsConfig,
    diags: &mut Vec<Diagnostic>,
) {
    let kind = node.kind();
    let kind_str: &str = &kind;

    // 1. Cognitive Complexity on functions / methods
    if is_function_node(kind_str) {
        let score = compute_cognitive_complexity(node);
        if score > cfg.max_cognitive_complexity {
            let span = preview_span(node);
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diags.push(
                Diagnostic::new(
                    RULE_COGNITIVE_COMPLEXITY,
                    LINTER_NAME,
                    Severity::Warning,
                    format!(
                        "function has Cognitive Complexity {score} (exceeds threshold {})",
                        cfg.max_cognitive_complexity
                    ),
                    loc,
                )
                .with_category(RuleCategory::Smell)
                .with_confidence(Confidence::High)
                .with_hint(
                    Hint::new("Reduce nesting depth and branching by extracting cohesive helper functions or using early returns.")
                        .with_steps([
                            "Invert guard conditions to return early instead of nesting.",
                            "Extract inner loop/branch bodies into well-named helper functions.",
                        ]),
                ),
            );
        }
    }

    // 2. God Class / God Struct / oversized `impl`
    if is_class_like_node(kind_str) {
        let methods = count_direct_methods(node);
        if methods > cfg.max_class_methods {
            let span = preview_span(node);
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diags.push(
                Diagnostic::new(
                    RULE_GOD_CLASS,
                    LINTER_NAME,
                    Severity::Warning,
                    format!(
                        "type/class declares {methods} methods (exceeds advisory God Class threshold {})",
                        cfg.max_class_methods
                    ),
                    loc,
                )
                .with_category(RuleCategory::Smell)
                .with_confidence(Confidence::Medium)
                .with_hint(
                    Hint::new("Decompose this type into smaller, cohesive collaborators with single responsibilities.")
                        .with_steps([
                            "Cluster methods that operate on the same subset of fields.",
                            "Extract each cluster into its own component, service, or helper module.",
                        ]),
                ),
            );
        }
    }

    // 3. Stringly-typed branching (chained if / else if comparing same expression to string literals)
    if is_if_node(kind_str) && !is_chained_else_if(node) {
        let mut counts = BTreeMap::new();
        collect_string_comparisons_in_chain(node, &mut counts);
        for (lhs, (arms, literals)) in counts {
            if arms.min(literals.len()) >= cfg.min_stringly_branches {
                let span = preview_span(node);
                let loc =
                    Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
                diags.push(
                    Diagnostic::new(
                        RULE_STRINGLY_TYPED_BRANCHING,
                        LINTER_NAME,
                        Severity::Hint,
                        format!(
                            "`{lhs}` is compared against {} distinct string literals in a branch chain (stringly-typed dispatch)",
                            literals.len()
                        ),
                        loc,
                    )
                    .with_category(RuleCategory::Smell)
                    .with_confidence(Confidence::Medium)
                    .with_hint(
                        Hint::new("Replace raw string comparisons with a typed enum, constant table, or polymorphic dispatch.")
                            .with_steps([
                                "Parse or map incoming strings into a strongly typed enum at the boundary.",
                                "Use exhaustive `match`/`switch` on the enum so missing cases are caught at compile time.",
                            ]),
                    ),
                );
                break;
            }
        }
    }

    let mut names = BTreeMap::new();
    for function in direct_functions(node) {
        if let Some((name, span)) = function_name(&function) {
            names.entry(name).or_insert(span);
        }
    }
    if names.len() > 1 {
        check_similar_names(ctx, &names, diags);
    }
}

// Python wraps a decorated declaration once, even for stacked decorators.
// Follow only its definition field: descendants can belong to another scope.
fn direct_functions<'a, 'tree>(
    node: &'a Node<'tree, StrDoc<SupportLang>>,
) -> impl Iterator<Item = Node<'tree, StrDoc<SupportLang>>> + 'a {
    node.children().filter_map(|child| {
        let kind = child.kind();
        if kind == "decorated_definition" && matches!(child.lang(), SupportLang::Python) {
            let definition = child.field("definition")?;
            return is_function_node(&definition.kind()).then_some(definition);
        }
        is_function_node(&kind).then_some(child)
    })
}

const SIBLING_NAME_BYTES: std::ops::RangeInclusive<usize> = 8..=64;

fn function_name(node: &Node<'_, StrDoc<SupportLang>>) -> Option<(String, Span)> {
    let name = node.field("name")?;
    let text = name.text();
    if !SIBLING_NAME_BYTES.contains(&text.len())
        || !text.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
    {
        return None;
    }
    let range = name.range();
    Some((text.into_owned(), Span::new(range.start, range.end)))
}

/// Probe a bounded set of edits per declaration instead of comparing all pairs.
// rule-source: smells/similar-function-names edits
fn check_similar_names(
    ctx: &FileContext,
    names: &BTreeMap<String, Span>,
    diags: &mut Vec<Diagnostic>,
) {
    let location =
        |span: Span| Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
    for (name, span) in names {
        let bytes = name.as_bytes();
        for i in 0..bytes.len() - 1 {
            let (a, b) = (bytes[i], bytes[i + 1]);
            if !a.is_ascii_lowercase() || !b.is_ascii_lowercase() {
                continue;
            }
            let mut candidate = name.clone();
            let removed = candidate.remove(i);
            // A word prefix often signals a variant, e.g. test_glob and test_iglob.
            if i == 0 || !bytes[i - 1].is_ascii_lowercase() || !names.contains_key(&candidate) {
                // One ordering suffices for each transposed pair.
                if a >= b {
                    continue;
                }
                candidate.insert(i + 1, removed);
            }
            if let Some(other) = names.get(&candidate) {
                diags.push(Diagnostic::new(
                    RULE_SIMILAR_NAMES, LINTER_NAME, Severity::Hint,
                    format!("Sibling functions `{name}` and `{candidate}` have nearly identical names. Check their spelling and callers."),
                    location(*span),
                ).with_category(RuleCategory::Smell).with_confidence(Confidence::Low)
                 .with_related(location(*other), "Similar declaration"));
                break;
            }
        }
    }
}

fn is_function_node(kind: &str) -> bool {
    matches!(
        kind,
        "function_item"
            | "function_definition"
            | "function_declaration"
            | "method_declaration"
            | "method_definition"
            | "arrow_function"
    )
}

fn is_class_like_node(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration" | "class_definition" | "class_specifier" | "impl_item"
    )
}

fn is_if_node(kind: &str) -> bool {
    matches!(kind, "if_statement" | "if_expression")
}

fn is_chained_else_if(node: &Node<'_, StrDoc<SupportLang>>) -> bool {
    node.parent().is_some_and(|p| {
        let pk = p.kind();
        matches!(
            pk.as_ref(),
            "else_clause" | "elif_clause" | "if_statement" | "if_expression"
        )
    })
}

/// Computes Sonar-style nesting-weighted Cognitive Complexity for a function AST subtree.
// rule-source: smells/cognitive-complexity metric
fn compute_cognitive_complexity(node: &Node<'_, StrDoc<SupportLang>>) -> usize {
    let mut score = 0usize;
    let mut pending = vec![(node.clone(), 0)];
    while let Some((parent, nesting)) = pending.pop() {
        for child in parent.children() {
            let kind = child.kind();
            let k: &str = &kind;
            // Skip nested inner function definitions (counted independently)
            if is_function_node(k) {
                continue;
            }
            let child_nesting = match k {
                "if_statement"
                | "if_expression"
                | "for_statement"
                | "for_expression"
                | "for_in_statement"
                | "foreach_statement"
                | "while_statement"
                | "while_expression"
                | "loop_expression"
                | "do_statement"
                | "switch_statement"
                | "switch_expression"
                | "match_expression"
                | "catch_clause"
                | "except_clause"
                | "conditional_expression"
                | "ternary_expression" => {
                    score += 1 + nesting;
                    nesting + 1
                }
                "else_clause" | "elif_clause" => {
                    score += 1;
                    nesting
                }
                "binary_expression" | "boolean_operator" => {
                    // Only direct operator tokens belong to this expression. Descending
                    // into operand text also counts comments, strings and inner operators.
                    if child.children().any(|token| {
                        !token.is_named()
                            && matches!(token.kind().as_ref(), "&&" | "||" | "and" | "or")
                    }) {
                        score += 1;
                    }
                    nesting
                }
                _ => nesting,
            };
            pending.push((child, child_nesting));
        }
    }
    score
}

// rule-source: smells/god-class metric
fn count_direct_methods(node: &Node<'_, StrDoc<SupportLang>>) -> usize {
    let mut count = 0usize;
    for child in node.children() {
        let k = child.kind();
        if is_function_node(&k) {
            count += 1;
        } else if matches!(
            k.as_ref(),
            "declaration_list" | "class_body" | "field_declaration_list" | "block"
        ) {
            count += direct_functions(&child).count();
        }
    }
    count
}

// rule-source: smells/stringly-typed-branching tree
fn collect_string_comparisons_in_chain(
    node: &Node<'_, StrDoc<SupportLang>>,
    out: &mut dispatch::Counts,
) {
    let mut pending = vec![node.clone()];
    while let Some(branch) = pending.pop() {
        if let Some(cond) = branch.field("condition") {
            dispatch::collect(cond, out);
        }
        pending.extend(branch.children().filter(|child| {
            matches!(
                child.kind().as_ref(),
                "elif_clause" | "else_clause" | "if_statement" | "if_expression"
            )
        }));
    }
}

fn json_complexity(v: &serde_json::Value) -> (usize, usize) {
    match v {
        serde_json::Value::Object(map) => {
            let mut max_d = 1;
            let mut keys = map.len();
            for val in map.values() {
                let (d, k) = json_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        serde_json::Value::Array(arr) => {
            let mut max_d = 1;
            let mut keys = 0;
            for val in arr {
                let (d, k) = json_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_) => (0, 0),
    }
}

fn toml_complexity(v: &toml::Value) -> (usize, usize) {
    match v {
        toml::Value::Table(map) => {
            let mut max_d = 1;
            let mut keys = map.len();
            for val in map.values() {
                let (d, k) = toml_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        toml::Value::Array(arr) => {
            let mut max_d = 1;
            let mut keys = 0;
            for val in arr {
                let (d, k) = toml_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        toml::Value::String(_)
        | toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_) => (0, 0),
    }
}

fn yaml_complexity(v: &serde_yaml::Value) -> (usize, usize) {
    match v {
        serde_yaml::Value::Mapping(map) => {
            let mut max_d = 1;
            let mut keys = map.len();
            for val in map.values() {
                let (d, k) = yaml_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        serde_yaml::Value::Sequence(arr) => {
            let mut max_d = 1;
            let mut keys = 0;
            for val in arr {
                let (d, k) = yaml_complexity(val);
                max_d = max_d.max(1 + d);
                keys += k;
            }
            (max_d, keys)
        }
        serde_yaml::Value::Null
        | serde_yaml::Value::Bool(_)
        | serde_yaml::Value::Number(_)
        | serde_yaml::Value::String(_)
        | serde_yaml::Value::Tagged(_) => (0, 0),
    }
}

#[cfg(test)]
mod complexity_tests {
    use super::*;
    use ast_grep_language::LanguageExt;

    fn score(lang: SupportLang, source: &str) -> usize {
        let tree = lang.ast_grep(source);
        let function = tree
            .root()
            .dfs()
            .find(|n| is_function_node(&n.kind()))
            .unwrap();
        compute_cognitive_complexity(&function)
    }

    #[test]
    fn counts_only_each_expressions_own_boolean_operator() {
        for (expr, expected) in [
            ("a and b", 1),
            ("a and(b)", 1),
            ("a\tor\tb", 1),
            ("a == ' and '", 0),
            ("(a and b) or c", 2),
            ("a and (b == '||')", 1),
        ] {
            assert_eq!(
                score(
                    SupportLang::Python,
                    &format!("def f(a,b,c):\n    return {expr}\n")
                ),
                expected,
                "{expr}"
            );
        }
        for (expr, expected) in [
            ("a == \"&&\"", 0),
            ("a /* || */ == b", 0),
            ("(a && b) == c", 1),
            ("a && b || c", 2),
            ("a && b && c", 2),
            ("a & b", 0),
            ("a and(b)", 1),
        ] {
            assert_eq!(
                score(SupportLang::Cpp, &format!("bool f() {{ return {expr}; }}")),
                expected,
                "{expr}"
            );
        }
        assert_eq!(score(SupportLang::Rust, "fn f() { (a || b) == c; }"), 1);
        assert_eq!(
            score(
                SupportLang::JavaScript,
                "function f() { return a === ' or '; }"
            ),
            0
        );
    }

    #[test]
    fn long_comparison_chain_does_not_recount_a_nested_conjunction() {
        let source = format!("bool f() {{ return (a && b){}; }}", " == c".repeat(4096));
        assert_eq!(score(SupportLang::Cpp, &source), 1);
    }
}

#[cfg(test)]
mod declaration_tests {
    use super::*;
    use ast_grep_language::LanguageExt;

    fn check(source: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(
            "game.py".into(),
            "game.py".into(),
            source.as_bytes().to_vec(),
        );
        let cfg = StructuralSmellsConfig {
            max_class_methods: 1,
            ..Default::default()
        };
        let mut hits = Vec::new();
        check_cst_smells(&ctx, &SupportLang::Python.ast_grep(source), &cfg, &mut hits);
        hits
    }

    #[test]
    fn sibling_names_must_both_qualify_before_comparing() {
        for (length, expected) in [(7, false), (8, true), (64, true), (65, false)] {
            let tail = "x".repeat(length - 2);
            let source = format!("def qr{tail}(): pass\ndef rq{tail}(): pass\n");
            let hits = check(&source);
            if expected {
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].rule_id, RULE_SIMILAR_NAMES);
                assert_eq!(hits[0].location.span, Some(Span::new(4, 4 + length)));
            } else {
                assert!(hits.is_empty(), "{source}");
            }
        }
        for (left, right) in [
            ("abcdefgh", "acdefgh"),
            ("éabcdef", "ébacdef"),
            ("level_01", "level_10"),
        ] {
            assert_eq!(
                check(&format!("def {left}(): pass\ndef {right}(): pass\n")).len(),
                0
            );
        }
    }

    #[test]
    fn decorators_preserve_direct_methods_and_sibling_name_anchors() {
        for decorators in ["", "@staticmethod\n", "@custom(1)\n@staticmethod\n"] {
            let functions =
                format!("def render_mesh(): pass\n{decorators}async def rendder_mesh(): pass\n");
            let class = format!(
                "@custom\nclass Renderer:\n    {}",
                functions.trim_end().replace('\n', "\n    ")
            );
            for (source, is_class) in [(functions, false), (class, true)] {
                let hits = check(&source);
                let mut iter = hits.iter();
                if is_class {
                    let class = iter.next().unwrap();
                    assert_eq!(class.rule_id, RULE_GOD_CLASS);
                    assert!(class.message.contains("declares 2 methods"));
                    assert_eq!(
                        class.location.span.unwrap().start,
                        source.find("class Renderer").unwrap()
                    );
                }
                let names = iter.next().unwrap();
                assert_eq!(names.rule_id, RULE_SIMILAR_NAMES);
                let span = |name: &str| {
                    let start = source.find(name).unwrap();
                    Some(Span::new(start, start + name.len()))
                };
                assert_eq!(names.location.span, span("rendder_mesh"));
                assert_eq!(names.related.len(), 1);
                assert_eq!(names.related[0].location.span, span("render_mesh"));
                assert!(iter.next().is_none());
            }
        }
    }

    #[test]
    fn decorated_nested_declarations_are_not_siblings() {
        for source in [
            "class Renderer:\n    def render_mesh(self): pass\n    @custom\n    class Inner:\n        @custom\n        def rendder_mesh(): pass\n",
            "class Renderer:\n    @custom\n    def render_mesh(self):\n        @custom\n        def rendder_mesh(): pass\n",
        ] {
            assert!(check(source).is_empty(), "{source}");
        }
    }
}
