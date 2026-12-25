//! Unreal Engine C++ Garbage Collection, `UPROPERTY`/`TObjectPtr`, Incremental Cook,
//! and Shipping assertion safety checks.
//!
//! Designed to avoid classic Unreal false positives:
//! - Tracks `UCLASS`/`USTRUCT` member scope depth and skips function bodies so local stack
//!   variables are never flagged as missing `UPROPERTY()`.
//! - Supports studio-fork macro aliases via `UnrealAliasesConfig`.

use lintpile_core::{
    version_satisfies, Confidence, Diagnostic, FileContext, Hint, LintpileConfig, Location,
    RuleCategory, Severity, Span, UnrealLinterConfig,
};

use crate::{
    LINTER_NAME, RULE_CPP_CHECK_SIDE_EFFECT, RULE_CPP_HARDCODED_GAME_PATH,
    RULE_CPP_RAW_UOBJECT_MEMBER, RULE_CPP_STL_UOBJECT, RULE_CPP_TRANSIENT_GC_NOTE,
};

const UNREAL_MARKERS: &[&str] = &[
    "UCLASS",
    "USTRUCT",
    "GENERATED_BODY",
    "GENERATED_UCLASS_BODY",
    "UPROPERTY",
    "UFUNCTION",
    "TObjectPtr",
    "ConstructorHelpers",
    "StaticLoadObject",
    "LoadObject<",
    "UE_LOG",
    "checkf(",
];

const STL_CONTAINERS: &[&str] = &[
    "std::vector<",
    "std::unordered_map<",
    "std::map<",
    "std::set<",
    "std::unordered_set<",
    "std::list<",
    "std::deque<",
];

const HARDCODED_LOADER_CALLS: &[&str] = &[
    "StaticLoadObject",
    "LoadObject",
    "FindObject",
    "FObjectFinder",
    "FClassFinder",
];

/// Returns true if the file is a C++ file containing Unreal markers (or in an Unreal target repo).
pub fn is_unreal_cpp_file(ctx: &FileContext, config: &LintpileConfig) -> bool {
    if crate::SourceKind::from_path(&ctx.rel_path) != Some(crate::SourceKind::Cpp) {
        return false;
    }
    let Some(text) = ctx.text() else {
        return false;
    };
    if UNREAL_MARKERS.iter().any(|m| text.contains(m)) {
        return true;
    }
    config
        .targets
        .keys()
        .any(|k| k.eq_ignore_ascii_case("unreal"))
        && (text.contains("check(") || text.contains("/Game/"))
}

pub fn check_cpp_file(ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
    let cfg = &config.linters.unreal;
    if !cfg.check_cpp_cook || !is_unreal_cpp_file(ctx, config) {
        return Vec::new();
    }
    let Some(text) = ctx.text() else {
        return Vec::new();
    };

    let recommend_tobjectptr = config
        .targets
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("unreal"))
        .is_none_or(|(_, v)| version_satisfies(v, ">=5.0"));

    let mut diagnostics = Vec::new();
    scan_reflected_members(ctx, text, cfg, recommend_tobjectptr, &mut diagnostics);
    scan_line_patterns(ctx, text, &mut diagnostics);
    check_loader_paths(ctx, text, &mut diagnostics);
    diagnostics
}

#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
struct ScopeTracker {
    pending_reflected_type: bool,
    reflected_brace_depth: Option<usize>,
    brace_depth: usize,
    saw_property_macro: bool,
    saw_transient_property: bool,
    in_block_comment: bool,
}

fn scan_reflected_members(
    ctx: &FileContext,
    text: &str,
    cfg: &UnrealLinterConfig,
    recommend_tobjectptr: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut tracker = ScopeTracker::default();
    let mut offset = 0usize;

    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let stripped = strip_line_comments(line, &mut tracker.in_block_comment);
        let trimmed = stripped.trim();

        process_member_line(
            ctx,
            trimmed,
            offset,
            line.len(),
            cfg,
            recommend_tobjectptr,
            &mut tracker,
            diagnostics,
        );

        offset += raw_line.len();
    }
}

#[allow(clippy::too_many_arguments)]
fn process_member_line(
    ctx: &FileContext,
    trimmed: &str,
    line_start: usize,
    line_len: usize,
    cfg: &UnrealLinterConfig,
    recommend_tobjectptr: bool,
    tracker: &mut ScopeTracker,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if trimmed.is_empty() {
        return;
    }

    if is_reflected_type_macro(trimmed, &cfg.aliases.reflected_type_macros) {
        tracker.pending_reflected_type = true;
    }

    let opens = trimmed.bytes().filter(|&b| b == b'{').count();
    let closes = trimmed.bytes().filter(|&b| b == b'}').count();

    if tracker.pending_reflected_type && opens > 0 {
        tracker.reflected_brace_depth = Some(tracker.brace_depth + 1);
        tracker.pending_reflected_type = false;
    }

    let in_class_body = tracker
        .reflected_brace_depth
        .is_some_and(|d| tracker.brace_depth == d && opens == 0 && closes == 0);

    if in_class_body {
        inspect_class_body_line(
            ctx,
            trimmed,
            Span::new(line_start, line_start + line_len),
            cfg,
            recommend_tobjectptr,
            tracker,
            diagnostics,
        );
    }

    tracker.brace_depth = tracker
        .brace_depth
        .saturating_add(opens)
        .saturating_sub(closes);
    if let Some(target_depth) = tracker.reflected_brace_depth {
        if tracker.brace_depth < target_depth {
            tracker.reflected_brace_depth = None;
            tracker.saw_property_macro = false;
            tracker.saw_transient_property = false;
        }
    }
}

fn inspect_class_body_line(
    ctx: &FileContext,
    trimmed: &str,
    span: Span,
    cfg: &UnrealLinterConfig,
    recommend_tobjectptr: bool,
    tracker: &mut ScopeTracker,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if is_property_macro(trimmed, &cfg.aliases.property_macros) {
        tracker.saw_property_macro = true;
        tracker.saw_transient_property = trimmed.contains("Transient");
        return;
    }

    if trimmed.starts_with('#')
        || trimmed.starts_with("GENERATED_")
        || trimmed.ends_with(':')
        || trimmed.starts_with("UFUNCTION")
    {
        return;
    }

    if let Some(type_name) = extract_uobject_pointer_member(trimmed) {
        if !tracker.saw_property_macro {
            emit_raw_uobject_member(ctx, span, type_name, recommend_tobjectptr, diagnostics);
        } else if tracker.saw_transient_property {
            emit_transient_gc_note(ctx, span, type_name, diagnostics);
        }
    } else if tracker.saw_transient_property && trimmed.contains("TObjectPtr<") {
        emit_transient_gc_note(ctx, span, "TObjectPtr", diagnostics);
    }

    if trimmed.contains(';') {
        tracker.saw_property_macro = false;
        tracker.saw_transient_property = false;
    }
}

fn emit_raw_uobject_member(
    ctx: &FileContext,
    span: Span,
    type_name: &str,
    recommend_tobjectptr: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
    let replacement_hint = if recommend_tobjectptr {
        format!("Annotate with `UPROPERTY()` and prefer `TObjectPtr<{type_name}>` on Unreal Engine 5+ for GC and Zen Incremental Cook tracking.")
    } else {
        format!("Annotate `{type_name}*` with `UPROPERTY()` so Unreal's Garbage Collector tracks this reference.")
    };
    diagnostics.push(
        Diagnostic::new(
            RULE_CPP_RAW_UOBJECT_MEMBER,
            LINTER_NAME,
            Severity::Error,
            format!(
                "Raw `{type_name}*` member in UCLASS/USTRUCT without `UPROPERTY()` risks dangling GC pointers"
            ),
            loc,
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)
        .with_hint(Hint::new(replacement_hint).with_steps([
            "Add `UPROPERTY()` above the member declaration for strong GC tracking.".to_string(),
            format!("If the reference should not keep the object alive, use `TWeakObjectPtr<{type_name}>` instead."),
        ])),
    );
}

fn emit_transient_gc_note(
    ctx: &FileContext,
    span: Span,
    type_name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let loc = Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
    diagnostics.push(
        Diagnostic::new(
            RULE_CPP_TRANSIENT_GC_NOTE,
            LINTER_NAME,
            Severity::Hint,
            format!(
                "`UPROPERTY(Transient)` on `{type_name}` skips serialization but still keeps the target alive in GC"
            ),
            loc,
        )
        .with_category(RuleCategory::Smell)
        .with_confidence(Confidence::Medium)
        .with_hint(Hint::new(
            "Keep `UPROPERTY(Transient)` if a strong runtime-only GC reference is intended; switch to `TWeakObjectPtr<T>` if you intended a non-owning reference.",
        )),
    );
}

fn scan_line_patterns(ctx: &FileContext, text: &str, diagnostics: &mut Vec<Diagnostic>) {
    let mut in_block_comment = false;
    let mut offset = 0usize;

    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let stripped = strip_line_comments(line, &mut in_block_comment);
        let trimmed = stripped.trim();

        if !trimmed.is_empty() {
            let span = Span::new(offset, offset + line.len());
            check_stl_uobject_container(ctx, trimmed, span, diagnostics);
            check_shipping_assertion_side_effect(ctx, trimmed, span, diagnostics);
        }

        offset += raw_line.len();
    }
}

fn check_stl_uobject_container(
    ctx: &FileContext,
    trimmed: &str,
    span: Span,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for &container in STL_CONTAINERS {
        let Some(pos) = trimmed.find(container) else {
            continue;
        };
        let rest = &trimmed[pos + container.len()..];
        let Some(close) = rest.find('>') else {
            continue;
        };
        let inner = &rest[..close];
        if contains_uobject_pointer_token(inner) {
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diagnostics.push(
                Diagnostic::new(
                    RULE_CPP_STL_UOBJECT,
                    LINTER_NAME,
                    Severity::Error,
                    format!(
                        "STL container `{container}...>` stores raw `UObject*` pointers invisible to Unreal GC"
                    ),
                    loc,
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_hint(
                    Hint::new("Use Unreal containers (`TArray`, `TMap`, `TSet`) annotated with `UPROPERTY()` or store `TWeakObjectPtr<T>`.").with_steps([
                        "Replace the STL container with `TArray<TObjectPtr<T>>` / `TMap<..., TObjectPtr<T>>` and annotate with `UPROPERTY()`.".to_string(),
                        "If outside a UCLASS/USTRUCT, store `TWeakObjectPtr<T>` or implement `FGCObject::AddReferencedObjects`.".to_string(),
                    ]),
                ),
            );
            return;
        }
    }
}

fn check_loader_paths(ctx: &FileContext, text: &str, diagnostics: &mut Vec<Diagnostic>) {
    if !text.contains("/Game/") || !HARDCODED_LOADER_CALLS.iter().any(|s| text.contains(s)) {
        return;
    }
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_cpp::LANGUAGE.into())
        .is_err()
    {
        return;
    }
    let Some(tree) = parser.parse(text, None) else {
        return;
    };
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if matches!(node.kind(), "call_expression" | "init_declarator")
            && loader_argument(node, text).is_some_and(|arg| is_game_literal(arg, text))
        {
            let span = Span::new(node.start_byte(), node.end_byte());
            let location =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diagnostics.push(
                Diagnostic::new(
                    RULE_CPP_HARDCODED_GAME_PATH,
                    LINTER_NAME,
                    Severity::Warning,
                    "Hardcoded /Game/ asset path in a loader call requires cook coverage review",
                    location,
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_hint(Hint::new("Verify the package is included for the intended target or use a configured soft asset reference.")),
            );
        }
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return;
                }
            }
        }
    }
}

fn argument(list: tree_sitter::Node<'_>, index: usize) -> Option<tree_sitter::Node<'_>> {
    let mut cursor = list.walk();
    let mut args = list
        .named_children(&mut cursor)
        .filter(|arg| !arg.is_extra());
    args.nth(index)
}

fn loader_argument<'a>(node: tree_sitter::Node<'a>, text: &str) -> Option<tree_sitter::Node<'a>> {
    let (callee, args) = if node.kind() == "init_declarator" {
        let value = node.child_by_field_name("value")?;
        if !matches!(value.kind(), "argument_list" | "initializer_list") {
            return None;
        }
        (node.parent()?.child_by_field_name("type")?, value)
    } else {
        (
            node.child_by_field_name("function")?,
            node.child_by_field_name("arguments")?,
        )
    };
    let mut name = callee;
    let mut scope = None;
    if name.kind() == "qualified_identifier" {
        scope = name
            .child_by_field_name("scope")
            .map(|n| &text[n.byte_range()]);
        name = name.child_by_field_name("name")?;
    }
    if scope.is_none()
        && (node.kind() != "call_expression"
            || !matches!(name.kind(), "identifier" | "template_function"))
    {
        return None;
    }
    let base = name.child_by_field_name("name").unwrap_or(name);
    let index = match (scope, &text[base.byte_range()]) {
        (None, "StaticLoadObject") => 2,
        (None, "LoadObject" | "FindObject") => 1,
        (Some("ConstructorHelpers"), "FObjectFinder" | "FClassFinder") => 0,
        _ => return None,
    };
    argument(args, index)
}

fn strip_parentheses(mut node: tree_sitter::Node<'_>) -> Option<tree_sitter::Node<'_>> {
    while node.kind() == "parenthesized_expression" {
        node = argument(node, 0)?;
    }
    Some(node)
}

fn is_game_literal(node: tree_sitter::Node<'_>, text: &str) -> bool {
    let Some(mut node) = strip_parentheses(node) else {
        return false;
    };
    if node.kind() == "call_expression" {
        let Some(function) = node.child_by_field_name("function") else {
            return false;
        };
        if &text[function.byte_range()] != "TEXT" {
            return false;
        }
        let Some(inner) = node
            .child_by_field_name("arguments")
            .and_then(|args| argument(args, 0))
            .and_then(strip_parentheses)
        else {
            return false;
        };
        node = inner;
    }
    node.kind() == "string_literal"
        && text[node.byte_range()]
            .split_once('"')
            .is_some_and(|(_, s)| s.starts_with("/Game/"))
}

fn check_shipping_assertion_side_effect(
    ctx: &FileContext,
    trimmed: &str,
    span: Span,
    diagnostics: &mut Vec<Diagnostic>,
) {
    const CHECK_MACROS: &[&str] = &["check(", "checkf(", "checkSlow("];
    for &macro_pat in CHECK_MACROS {
        let Some(pos) = trimmed.find(macro_pat) else {
            continue;
        };
        if pos > 0 {
            let prev = trimmed.as_bytes()[pos - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' {
                continue;
            }
        }
        let args_start = pos + macro_pat.len();
        let Some(expr) = extract_balanced_parens(&trimmed[args_start..]) else {
            continue;
        };
        if has_mutating_operator(expr) {
            let loc =
                Location::file(ctx.rel_path.clone()).with_span(span, ctx.line_col(span.start));
            diagnostics.push(
                Diagnostic::new(
                    RULE_CPP_CHECK_SIDE_EFFECT,
                    LINTER_NAME,
                    Severity::Error,
                    format!(
                        "Mutating side effect inside `{macro_pat}...)` will be stripped in Shipping builds"
                    ),
                    loc,
                )
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_hint(
                    Hint::new("Move the mutation out of `check(...)` or use `verify(...)` if the expression must execute in Shipping builds."),
                ),
            );
            return;
        }
    }
}

fn extract_balanced_parens(rest: &str) -> Option<&str> {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut prev_escape = false;
    for (idx, ch) in rest.char_indices() {
        if in_string {
            if ch == '"' && !prev_escape {
                in_string = false;
            }
            prev_escape = ch == '\\' && !prev_escape;
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[..idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn has_mutating_operator(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut in_string = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if in_string {
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() {
            let pair = (b, bytes[i + 1]);
            if matches!(pair, (b'+', b'+') | (b'-', b'-')) {
                return true;
            }
            if matches!(pair, (b'=' | b'!' | b'<' | b'>', b'=')) {
                i += 2;
                continue;
            }
        }
        if b == b'=' {
            return true;
        }
        i += 1;
    }
    false
}

fn is_reflected_type_macro(trimmed: &str, macros: &[String]) -> bool {
    macros.iter().any(|m| {
        trimmed
            .strip_prefix(m.as_str())
            .is_some_and(|rest| rest.trim_start().starts_with('('))
    })
}

fn is_property_macro(trimmed: &str, macros: &[String]) -> bool {
    macros.iter().any(|m| {
        trimmed
            .strip_prefix(m.as_str())
            .is_some_and(|rest| rest.trim_start().starts_with('('))
    })
}

fn extract_uobject_pointer_member(trimmed: &str) -> Option<&str> {
    if !trimmed.ends_with(';') || !trimmed.contains('*') {
        return None;
    }
    // Skip function prototypes, static/type aliases, and smart pointers (`TObjectPtr<...>`).
    let before_eq = trimmed.split('=').next().unwrap_or(trimmed);
    // A closing parenthesis without a local opener ends a declaration begun
    // on a previous line. Include default arguments, but allow balanced calls
    // in field initializers. The helper starts with one implicit open paren.
    if before_eq.contains('(')
        || extract_balanced_parens(trimmed).is_some()
        || before_eq.starts_with("static ")
        || before_eq.starts_with("typedef ")
        || before_eq.starts_with("using ")
        || before_eq.starts_with("friend ")
        || before_eq.contains("TObjectPtr<")
        || before_eq.contains("TWeakObjectPtr<")
        || before_eq.contains("TSoftObjectPtr<")
    {
        return None;
    }
    let before_star = before_eq.split('*').next()?.trim();
    let type_token = before_star.split_whitespace().last()?;
    let clean = type_token
        .trim_start_matches("class ")
        .trim_start_matches("struct ");
    if is_unreal_uobject_type_name(clean) {
        Some(clean)
    } else {
        None
    }
}

fn contains_uobject_pointer_token(inner: &str) -> bool {
    for part in inner.split(',') {
        let trimmed = part.trim();
        let Some(before_star) = trimmed.strip_suffix('*') else {
            continue;
        };
        let token = before_star.split_whitespace().last().unwrap_or("");
        if is_unreal_uobject_type_name(token) {
            return true;
        }
    }
    false
}

fn is_unreal_uobject_type_name(token: &str) -> bool {
    const EXCLUDED: &[&str] = &["UINT", "UINT8", "UINT16", "UINT32", "UINT64", "ANSICHAR"];
    if token.len() < 3 || EXCLUDED.contains(&token) {
        return false;
    }
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let Some(second) = chars.next() else {
        return false;
    };
    if !matches!(first, 'U' | 'A') || !second.is_ascii_uppercase() {
        return false;
    }
    // Require at least one lowercase letter so ALL_CAPS macros like `API_EXPORT` aren't misread.
    token.chars().any(|c| c.is_ascii_lowercase())
        && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn strip_line_comments(line: &str, in_block_comment: &mut bool) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let mut in_string = false;

    while i < bytes.len() {
        if *in_block_comment {
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if !in_string && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            break;
        }
        if !in_string && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            in_string = !in_string;
        }
        if let Some(ch) = line[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;
    use lintpile_core::{FileContext, LintpileConfig};

    use super::*;

    fn loader_matches(text: &str) -> Vec<String> {
        let ctx = FileContext::from_bytes(
            "test.cpp".into(),
            "test.cpp".into(),
            text.as_bytes().to_vec(),
        );
        let mut diagnostics = Vec::new();
        check_loader_paths(&ctx, text, &mut diagnostics);
        diagnostics
            .iter()
            .map(|d| ctx.snippet(d.location.span.unwrap()).unwrap().to_owned())
            .collect()
    }

    #[test]
    fn loader_respects_target_file_type_and_cook_setting() {
        let source = br#"void F() { FindObject<T>(nullptr, TEXT("/Game/A")); }"#;
        let check = |file: &str, config: &LintpileConfig| {
            let ctx = FileContext::from_bytes(file.into(), file.into(), source.to_vec());
            check_cpp_file(&ctx, config)
                .into_iter()
                .filter(|d| d.rule_id == RULE_CPP_HARDCODED_GAME_PATH)
                .count()
        };
        let mut config = LintpileConfig::default();
        assert_eq!(check("test.cpp", &config), 0);
        config.targets.insert("unreal".into(), "5.5".into());
        assert_eq!(check("test.cpp", &config), 1);
        assert_eq!(check("test.txt", &config), 0);
        config.linters.unreal.check_cpp_cook = false;
        assert_eq!(check("test.cpp", &config), 0);
    }

    #[test]
    fn paths_belong_to_the_correct_loader_and_argument() {
        let text = r#"void Init() {
            // LoadObject<T>(nullptr, TEXT("/Game/Comment"));
            StaticLoadObject(C, nullptr, TEXT("/Engine/A"), TEXT("/Game/Other"));
            obj.LoadObject(nullptr, "/Game/Other");
            FindObject<T>(nullptr, TEXT("/Game/A")); LoadObject<T>(nullptr, "/Game/B");
            ConstructorHelpers::FClassFinder<T> Finder{TEXT("/Game/C")};
        }"#;
        assert_eq!(
            loader_matches(text),
            [
                r#"FindObject<T>(nullptr, TEXT("/Game/A"))"#,
                r#"LoadObject<T>(nullptr, "/Game/B")"#,
                r#"Finder{TEXT("/Game/C")}"#,
            ]
        );
    }

    proptest::proptest! {
        #[test]
        fn loader_layout_preserves_call_span(gap in "( |\t|\r?\n|/\\*gap\\*/){0,8}", game in proptest::bool::ANY) {
            let root = if game { "Game" } else { "Engine" };
            let call = format!(r#"LoadObject<T>(nullptr,{gap}TEXT("/{root}/A"))"#);
            let text = format!(r#"void Init() {{ {call}; Log("/Game/Other"); }}"#);
            proptest::prop_assert_eq!(loader_matches(&text), if game { vec![call] } else { vec![] });
        }
    }

    #[test]
    fn wrapped_parameters_are_not_reflected_fields() {
        for signature in [
            "void Get(int A, UWidget*& OutWidget);",
            "void Get(int A,\n UWidget*& OutWidget) override;",
            "void Get(TArray<TPair<int, int>> Values,\n UWidget* Optional = nullptr);",
            "void Get(\n UWidget* Optional = MakeWidget());",
        ] {
            let code = format!("UCLASS()\nclass UView : public UObject\n{{\n{signature}\n UWidget* Cached = FindWidget();\n UPROPERTY()\n UWidget* Managed;\n}};\n");
            let ctx = FileContext::from_bytes("View.h".into(), "View.h".into(), code.into_bytes());
            let findings = check_cpp_file(&ctx, &LintpileConfig::default());
            let fields: Vec<_> = findings
                .iter()
                .filter(|d| d.rule_id == RULE_CPP_RAW_UOBJECT_MEMBER)
                .collect();
            assert_eq!(fields.len(), 1, "{signature}: {fields:?}");
            let span = fields[0].location.span.unwrap();
            assert_eq!(
                &ctx.text().unwrap()[span.start..span.end],
                " UWidget* Cached = FindWidget();"
            );
        }
    }

    #[test]
    fn flags_raw_uobject_member_but_ignores_stack_locals_and_uproperty_members() {
        let header = r"
UCLASS()
class UMyComponent : public UActorComponent
{
    GENERATED_BODY()
public:
    UStaticMesh* UnmanagedMesh = nullptr;

    UPROPERTY()
    UStaticMesh* ManagedMesh = nullptr;

    UPROPERTY(Transient)
    AActor* CachedOwner = nullptr;

    void Helper()
    {
        UStaticMesh* StackLocal = nullptr;
        AActor* AnotherLocal = nullptr;
    }
};
";
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("Source/MyGame/MyComponent.h"),
            Utf8PathBuf::from("Source/MyGame/MyComponent.h"),
            header.as_bytes().to_vec(),
        );
        let diags = check_cpp_file(&ctx, &LintpileConfig::default());
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.rule_id == RULE_CPP_RAW_UOBJECT_MEMBER)
                .count(),
            1,
            "should flag only UnmanagedMesh, not stack locals or ManagedMesh: {diags:?}"
        );
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.rule_id == RULE_CPP_TRANSIENT_GC_NOTE)
                .count(),
            1
        );
    }

    #[test]
    fn detects_stl_uobject_hardcoded_game_path_and_check_side_effect() {
        let cpp = r#"
#include "MyActor.h"
void AMyActor::Init()
{
    std::vector<UObject*> LeakedRefs;
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("/Game/Props/SM_Crate.SM_Crate"));
    check(Count++ > 0);
    check(Mesh != nullptr);
    verify(Count++ > 0);
}
"#;
        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("unreal".into(), "5.5".into());
        let ctx = FileContext::from_bytes(
            Utf8PathBuf::from("Source/MyGame/MyActor.cpp"),
            Utf8PathBuf::from("Source/MyGame/MyActor.cpp"),
            cpp.as_bytes().to_vec(),
        );
        let diags = check_cpp_file(&ctx, &cfg);
        let ids: Vec<&str> = diags.iter().map(|d| d.rule_id.as_str()).collect();
        assert!(ids.contains(&RULE_CPP_STL_UOBJECT), "ids={ids:?}");
        assert!(ids.contains(&RULE_CPP_HARDCODED_GAME_PATH), "ids={ids:?}");
        assert!(ids.contains(&RULE_CPP_CHECK_SIDE_EFFECT), "ids={ids:?}");
        assert_eq!(diags.len(), 3, "diags={diags:?}");
    }
}
