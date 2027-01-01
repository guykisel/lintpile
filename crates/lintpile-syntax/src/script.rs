//! Borrow Python and JavaScript calls from an existing ast-grep tree.
//! This describes syntax, not name binding or argument values at runtime.
//!
//! ```
//! use ast_grep_language::{LanguageExt, SupportLang};
//! use lintpile_syntax::script::{top_level_calls, StringArgument};
//! let source = "audio.play(bus, ('splash'))";
//! let tree = SupportLang::Python.ast_grep(source);
//! let root = tree.root();
//! let call = top_level_calls(&root).unwrap().find(|c| c.matches_api("audio.play")).unwrap();
//! let StringArgument::Plain { content, .. } = call.string_argument(1) else { panic!() };
//! assert_eq!(&source[content.start..content.end], "splash");
//! ```
use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use unicode_normalization::UnicodeNormalization;

/// Direct expression statements only. Reject unsupported roots and recovered
/// syntax instead of returning an apparently complete empty inventory.
/// For nested calls, walk the tree with [`ScriptCall::from_node`] instead.
pub fn top_level_calls<'tree>(
    root: &SyntaxNode<'tree>,
) -> Option<impl Iterator<Item = ScriptCall<'tree>>> {
    if !matches!(
        (root.kind().as_ref(), root.lang()),
        ("module", SupportLang::Python) | ("program", SupportLang::JavaScript)
    ) || crate::node_has_error(root)
    {
        return None;
    }
    Some(
        root.children()
            .filter(|n| n.kind() == "expression_statement")
            .filter_map(|n| ScriptCall::from_statement(&n)),
    )
}

/// Evidence for a single written argument. Both ranges use original UTF-8 byte offsets.
#[derive(Debug, PartialEq, Eq)]
pub enum StringArgument {
    Absent,
    Other,
    Plain { token: Span, content: Span },
}

/// Borrow one Python or JavaScript call and its own callee. The caller
/// chooses the traversal and handles syntax errors in the surrounding file.
pub struct ScriptCall<'tree> {
    call: SyntaxNode<'tree>,
    function: SyntaxNode<'tree>,
}

// Both comments and Python line continuations are named grammar extras.
// Skip trivia, never a real operand (even when it isn't a literal).
pub(crate) fn is_operand(node: &SyntaxNode<'_>) -> bool {
    node.is_named() && !node.is_extra()
}

fn ungroup(mut node: SyntaxNode<'_>) -> SyntaxNode<'_> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = node.children().find(is_operand) else {
            break;
        };
        node = inner;
    }
    node
}

impl<'tree> ScriptCall<'tree> {
    /// Select a call during a walk of an existing tree. Does not validate the surrounding file.
    #[inline]
    pub fn from_node(call: SyntaxNode<'tree>) -> Option<Self> {
        if !matches!(
            (call.kind().as_ref(), call.lang()),
            ("call", SupportLang::Python) | ("call_expression", SupportLang::JavaScript)
        ) {
            return None;
        }
        let function = call.field("function")?;
        Some(Self { call, function })
    }

    // Only statement-level callers should unwrap the whole expression. A tree
    // walk already visits the inner call and must not count it again.
    fn from_statement(statement: &SyntaxNode<'tree>) -> Option<Self> {
        // Python can put a bare tuple's commas directly under the statement.
        if statement.children().any(|child| child.kind() == ",") {
            return None;
        }
        Self::from_node(ungroup(statement.child(0)?))
    }

    /// The callee expression without grouping parentheses. Inspect fields on this
    /// node rather than searching the call for an arbitrary nested identifier.
    pub fn callee(&self) -> SyntaxNode<'tree> {
        ungroup(self.function.clone())
    }

    /// Compare a dotted ASCII API name against the parsed chain. Whitespace and comments
    /// are immaterial, but calls, subscripts and extra qualifiers are not.
    pub fn matches_api(&self, api: &str) -> bool {
        self.api_root(api).is_some()
    }

    /// Keep the base identifier for callers that also ask which name is bound.
    pub fn api_root(&self, api: &str) -> Option<SyntaxNode<'tree>> {
        let mut node = self.callee();
        let mut path = api;
        while let Some((prefix, name)) = path.rsplit_once('.') {
            let field = match node.kind().as_ref() {
                "member_expression" => "property",
                "attribute" => "attribute",
                _ => return None,
            };
            if !matches_segment(&node.field(field)?, name) {
                return None;
            }
            node = ungroup(node.field("object")?);
            path = prefix;
        }
        (matches!(node.kind().as_ref(), "identifier" | "this") && matches_segment(&node, path))
            .then_some(node)
    }

    /// The complete call expression, including any grouping on its callee.
    pub fn node(&self) -> &SyntaxNode<'tree> {
        &self.call
    }

    /// Select a zero-based **written** argument, stripping grouping parentheses.
    /// A spread, keyword or generator is one expression, not its runtime expansion.
    /// A JS tagged template supplies the template itself, never an interpolation.
    pub fn argument(&self, index: usize) -> Option<SyntaxNode<'tree>> {
        let args = self.call.field("arguments")?;
        match args.kind().as_ref() {
            "arguments" | "argument_list" => {
                args.children().filter(is_operand).nth(index).map(ungroup)
            }
            _ => (index == 0).then_some(args),
        }
    }

    /// Inspect only the selected expression. Do not decode escapes or search descendants.
    pub fn string_argument(&self, index: usize) -> StringArgument {
        let Some(arg) = self.argument(index) else {
            return StringArgument::Absent;
        };
        if arg.kind() != "string" || !literal(&arg.text()) {
            return StringArgument::Other;
        }
        let range = arg.range();
        StringArgument::Plain {
            token: Span::new(range.start, range.end),
            content: Span::new(range.start + 1, range.end - 1),
        }
    }
}

/// Project both direct and nested calls for the same ordered vocabulary.
/// Callers choose which API slots, argument forms and statement positions matter.
pub fn project(
    cache: &lintpile_core::script::ScriptCalls,
    language: SupportLang,
    text: &str,
    apis: &[&str],
) -> Option<std::sync::Arc<Vec<lintpile_core::script::Call>>> {
    use ast_grep_language::LanguageExt;
    let extract = || {
        let _span = tracing::info_span!("lintpile::script_projection").entered();
        let tree = language.ast_grep(text);
        observations(&tree.root(), apis)
    };
    if language == SupportLang::Python {
        cache.python(text, apis, extract)
    } else {
        extract().map(std::sync::Arc::new)
    }
}

fn observations(root: &SyntaxNode<'_>, apis: &[&str]) -> Option<Vec<lintpile_core::script::Call>> {
    use crate::python_bindings::{Binding, Bindings};
    let direct: std::collections::BTreeSet<_> = top_level_calls(root)?
        .map(|c| {
            let r = c.node().range();
            (r.start, r.end)
        })
        .collect();
    let bindings = std::cell::OnceCell::new();
    let mut rows = Vec::new();
    for call in root.dfs().filter_map(ScriptCall::from_node) {
        let Some((api, base)) = apis
            .iter()
            .enumerate()
            .find_map(|(i, name)| call.api_root(name).map(|b| (i, b)))
        else {
            continue;
        };
        let literal = match call.string_argument(0) {
            StringArgument::Plain { token, content } => Some((token, content)),
            StringArgument::Absent | StringArgument::Other => None,
        };
        let binding = bindings
            .get_or_init(|| Bindings::collect(root))
            .as_ref()
            .and_then(|names| match names.lookup(&base) {
                Binding::Parameter(id) | Binding::LoopTarget(id) => {
                    let bytes = id.range();
                    Some(Span::new(bytes.start, bytes.end))
                }
                Binding::Import(_)
                | Binding::Assignment(_)
                | Binding::Unknown
                | Binding::NotFound => None,
            });
        let range = call.node().range();
        rows.push(lintpile_core::script::Call {
            api,
            statement: direct.contains(&(range.start, range.end)),
            literal,
            binding,
        });
    }
    Some(rows)
}

// Tree-sitter has already delimited an identifier. Compare each escape to
// one configured ASCII byte; never decode a dot into a path separator.
fn javascript_name(mut raw: &str, expected: &str) -> bool {
    for byte in expected.bytes() {
        if let Some(rest) = raw.strip_prefix(char::from(byte)) {
            raw = rest;
            continue;
        }
        let Some(escape) = raw.strip_prefix(r"\u") else {
            return false;
        };
        let digits = match escape.strip_prefix('{') {
            Some(braced) => braced.split_once('}'),
            None => escape.split_at_checked(4),
        };
        let Some((hex, rest)) = digits else {
            return false;
        };
        if u8::from_str_radix(hex, 16) != Ok(byte) {
            return false;
        }
        raw = rest;
    }
    raw.is_empty()
}

fn matches_segment(node: &SyntaxNode<'_>, expected: &str) -> bool {
    let raw = node.text();
    if raw == expected {
        return true;
    }
    if matches!(node.lang(), SupportLang::Python) {
        return !raw.is_ascii() && raw.nfkc().eq(expected.chars());
    }
    matches!(node.lang(), SupportLang::JavaScript)
        && raw.contains('\\')
        && javascript_name(&raw, expected)
}

fn literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[0], b'\'' | b'"')
        && bytes.first() == bytes.last()
        && !text[1..text.len() - 1].contains(['\\', '\'', '"'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ast_grep_language::LanguageExt;

    #[test]
    fn api_segments_follow_the_script_language_not_key_string_rules() {
        use SupportLang::{JavaScript, Python};
        for (lang, source, expected) in [
            (Python, "flagſ.ſet('a')", true),
            (Python, "ﬂags.set('a')", true),
            (Python, "flags.ṣet('a')", false),
            (Python, "flags.reset('a')", false),
            (JavaScript, r"flags.\u0073\u{65}t('a')", true),
            (JavaScript, r"flags.\u{173}et('a')", false),
            (JavaScript, "flags.ſet('a')", false),
            (JavaScript, r"flag\u0073.\u{000073}et('a')", true),
            (JavaScript, r"flags.\u017fet('a')", false),
            (JavaScript, r"flags.\u0073etMore('a')", false),
            (JavaScript, r"other.flag\u0073.set('a')", false),
            (JavaScript, r"flags['\u0073et']('a')", false),
        ] {
            let tree = lang.ast_grep(source);
            let root = tree.root();
            assert!(!crate::node_has_error(&root), "{source}");
            let call = root.dfs().find_map(ScriptCall::from_node).unwrap();
            assert_eq!(call.matches_api("flags.set"), expected, "{source}");
        }
    }

    #[test]
    fn script_calls_keep_callees_paired_with_their_own_arguments() {
        for lang in [SupportLang::Python, SupportLang::JavaScript] {
            let text = "pad.press\npad.press(other.press('jump'))\npad['press']('dash')\n";
            let tree = lang.ast_grep(text);
            let root = tree.root();
            assert!(!crate::node_has_error(&root));
            let calls: Vec<_> = root.dfs().filter_map(ScriptCall::from_node).collect();
            assert_eq!(calls.len(), 3);
            assert!(calls[0].matches_api("pad.press"));
            assert!(!calls[0].matches_api("press"));
            assert_eq!(calls[0].string_argument(0), StringArgument::Other);
            assert!(!calls[1].matches_api("pad.press"));
            assert!(calls[1].matches_api("other.press"));
            let StringArgument::Plain { content, .. } = calls[1].string_argument(0) else {
                panic!("expected a literal on the inner call");
            };
            assert_eq!(&text[content.start..content.end], "jump");
            assert!(!calls[2].matches_api("pad.press"));
        }
    }

    #[test]
    fn generator_bodies_are_not_literal_arguments() {
        for source in [
            "press('jump' for _ in ())",
            "press(('jump' for _ in ()))",
            "press(key for key in keys)",
        ] {
            let tree = SupportLang::Python.ast_grep(source);
            let root = tree.root();
            assert!(!crate::node_has_error(&root), "{source}");
            let call = root.dfs().find_map(ScriptCall::from_node).unwrap();
            assert_eq!(call.string_argument(0), StringArgument::Other, "{source}");
        }
    }

    #[test]
    fn first_argument_keeps_token_and_content_byte_ranges() {
        use StringArgument::{Absent, Other, Plain};

        for (lang, trivia) in [
            (SupportLang::Python, "# note\r\n"),
            (SupportLang::Python, "\\\r\n  "),
            (SupportLang::JavaScript, "/* note */"),
        ] {
            let prefix = format!("'é'\r\npress({trivia}");
            let start = prefix.len();
            let plain = |end| Plain {
                token: Span::new(start, end),
                content: Span::new(start + 1, end - 1),
            };
            for (args, expected) in [
                ("", Absent),
                ("'', key", plain(start + 2)),
                ("\"雪\", 'later'", plain(start + "\"雪\"".len())),
                ("key, 'later'", Other),
                ("lookup('nested')", Other),
                ("(lookup('nested'))", Other),
                ("('first', 'second')", Other),
                ("(key), 'later'", Other),
                ("('a' + 'b')", Other),
                (r"('a\nb')", Other),
                (r"'a\nb'", Other),
                ("'a' + 'b'", Other),
            ] {
                let source = format!("{prefix}{args})");
                let tree = lang.ast_grep(&source);
                let root = tree.root();
                assert!(!crate::node_has_error(&root), "{source}");
                let call = root.dfs().find_map(ScriptCall::from_node).unwrap();
                assert_eq!(call.string_argument(0), expected, "{source}");
            }
        }
    }

    #[test]
    fn select_written_arguments_without_following_wrappers_or_spreads() {
        for (lang, spread, gap) in [
            (SupportLang::Python, "*xs", "# note\r\n"),
            (SupportLang::JavaScript, "...xs", "/* note */"),
        ] {
            let source = format!("audio.play({spread}, {gap}(('雪')), wrap('later'))");
            let tree = lang.ast_grep(&source);
            let root = tree.root();
            let call = top_level_calls(&root).unwrap().next().unwrap();
            assert_eq!(call.node().text(), source);
            assert_eq!(call.argument(0).unwrap().text(), spread);
            assert_eq!(call.string_argument(0), StringArgument::Other);
            let StringArgument::Plain { token, content } = call.string_argument(1) else {
                panic!("expected the second string")
            };
            assert_eq!(&source[token.start..token.end], "'雪'");
            assert_eq!(&source[content.start..content.end], "雪");
            assert_eq!(call.string_argument(2), StringArgument::Other);
            assert_eq!(call.string_argument(3), StringArgument::Absent);
        }
    }

    #[test]
    fn top_level_scope_does_not_promote_nested_calls_or_recovered_syntax() {
        for lang in [SupportLang::Python, SupportLang::JavaScript] {
            let tree = lang.ast_grep("(audio.play)(lookup('key'))");
            let root = tree.root();
            let mut direct = top_level_calls(&root).unwrap();
            assert_eq!(direct.next().unwrap().callee().text(), "audio.play");
            assert!(direct.next().is_none());
            assert_eq!(root.dfs().filter_map(ScriptCall::from_node).count(), 2);
            let broken = lang.ast_grep("play('key'");
            assert!(top_level_calls(&broken.root()).is_none());
        }
        let tree = SupportLang::TypeScript.ast_grep("play('key')");
        let root = tree.root();
        assert!(top_level_calls(&root).is_none());
        assert!(root.dfs().find_map(ScriptCall::from_node).is_none());
    }

    #[test]
    fn bare_generator_and_tag_are_single_expressions() {
        for (lang, source, kind) in [
            (
                SupportLang::Python,
                "play('x' for x in xs)",
                "generator_expression",
            ),
            (
                SupportLang::JavaScript,
                "play`clip ${'x'}`",
                "template_string",
            ),
        ] {
            let tree = lang.ast_grep(source);
            let root = tree.root();
            let call = top_level_calls(&root).unwrap().next().unwrap();
            assert_eq!(call.argument(0).unwrap().kind(), kind);
            assert_eq!(call.string_argument(0), StringArgument::Other);
            assert_eq!(call.string_argument(1), StringArgument::Absent);
        }
    }
}
