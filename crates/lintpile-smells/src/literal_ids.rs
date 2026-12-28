//! Snapshot, literal-call and bounded edit operations shared by project-owned ID checks.
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::SupportLang;
use camino::Utf8Path;
use lintpile_core::{LintpileConfig, Severity, Span};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

/// One inventory serves all its outputs, including those downgraded to hints.
pub(super) fn inventory_enabled(
    cfg: &LintpileConfig,
    ids: impl IntoIterator<Item = &'static str>,
) -> bool {
    cfg.linters.yaml.enabled
        && ids
            .into_iter()
            .any(|id| cfg.effective_severity(id, Severity::Warning).is_some())
}

pub(super) fn valid_name(s: &str, allow_dollar: bool) -> bool {
    !s.is_empty()
        && s.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphabetic()
                || b == b'_'
                || (allow_dollar && b == b'$')
                || (i > 0 && b.is_ascii_digit())
        })
}

/// Return all nearby spellings, independent of the evidence stored for each key.
pub(super) fn candidates<'a, R, W>(
    reads: &'a BTreeMap<String, R>,
    writes: &'a BTreeMap<String, W>,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut candidates = BTreeMap::<&str, BTreeSet<&str>>::new();
    for read in reads.keys() {
        variants(read, |variant| {
            if let Some((write, _)) = writes.get_key_value(variant) {
                candidates.entry(read).or_default().insert(write);
            }
        });
    }
    // Probe both directions to find missing as well as extra letters.
    for write in writes.keys() {
        variants(write, |variant| {
            if let Some((read, _)) = reads.get_key_value(variant) {
                candidates.entry(read).or_default().insert(write);
            }
        });
    }
    candidates
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FirstArgument {
    Absent,
    Other,
    Plain { token: Span, content: Span },
}

/// Borrow one Python or JavaScript call and its own callee. The caller
/// chooses the traversal and handles syntax errors in the surrounding file.
pub(super) struct ScriptCall<'tree> {
    call: Node<'tree, StrDoc<SupportLang>>,
    function: Node<'tree, StrDoc<SupportLang>>,
}

// Both comments and Python line continuations are named grammar extras.
// Skip trivia, never a real operand (even when it isn't a literal).
fn is_operand(node: &Node<'_, StrDoc<SupportLang>>) -> bool {
    node.is_named() && !node.is_extra()
}

fn ungroup(mut node: Node<'_, StrDoc<SupportLang>>) -> Node<'_, StrDoc<SupportLang>> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = node.children().find(is_operand) else {
            break;
        };
        node = inner;
    }
    node
}

impl<'tree> ScriptCall<'tree> {
    #[inline]
    pub(super) fn from_node(call: Node<'tree, StrDoc<SupportLang>>) -> Option<Self> {
        if !matches!(call.kind().as_ref(), "call" | "call_expression") {
            return None;
        }
        let function = call.field("function")?;
        Some(Self { call, function })
    }

    // Only statement-level callers should unwrap the whole expression. A tree
    // walk already visits the inner call and must not count it again.
    pub(super) fn from_statement(statement: &Node<'tree, StrDoc<SupportLang>>) -> Option<Self> {
        // Python can put a bare tuple's commas directly under the statement.
        if statement.children().any(|child| child.kind() == ",") {
            return None;
        }
        Self::from_node(ungroup(statement.child(0)?))
    }

    // Walk the parsed chain, not the source spelling: whitespace and comments
    // are immaterial, but calls, subscripts and extra qualifiers are not.
    pub(super) fn matches_api(&self, api: &str) -> bool {
        let mut node = ungroup(self.function.clone());
        let mut path = api;
        while let Some((prefix, name)) = path.rsplit_once('.') {
            let field = match node.kind().as_ref() {
                "member_expression" => "property",
                "attribute" => "attribute",
                _ => return false,
            };
            if node
                .field(field)
                .is_none_or(|property| !matches_segment(&property, name))
            {
                return false;
            }
            let Some(object) = node.field("object") else {
                return false;
            };
            node = ungroup(object);
            path = prefix;
        }
        matches!(node.kind().as_ref(), "identifier" | "this") && matches_segment(&node, path)
    }

    /// Never search later arguments or decode escapes.
    pub(super) fn first_argument(&self) -> FirstArgument {
        let Some(args) = self.call.field("arguments") else {
            return FirstArgument::Absent;
        };
        // Python can put a generator directly in this field. Its first child
        // is the yielded expression, not the value supplied to the API.
        if args.kind() == "generator_expression" {
            return FirstArgument::Other;
        }
        let Some(arg) = args.children().find(is_operand) else {
            return FirstArgument::Absent;
        };
        // Strip only grouping around the selected argument, not a tuple,
        // sequence, generator or call that happens to contain a string.
        let arg = ungroup(arg);
        if arg.kind() != "string" || !literal(&arg.text()) {
            return FirstArgument::Other;
        }
        let range = arg.range();
        FirstArgument::Plain {
            token: Span::new(range.start, range.end),
            content: Span::new(range.start + 1, range.end - 1),
        }
    }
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

fn matches_segment(node: &Node<'_, StrDoc<SupportLang>>, expected: &str) -> bool {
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

// Only the spelling we edit is bounded. Deleting a letter can produce a
// seven-byte lookup, even though we never generate edits from that key.
const EDIT_SOURCE_BYTES: std::ops::RangeInclusive<usize> = 8..=64;

// Do not conflate numbered variants or word boundaries.
fn variants(key: &str, mut visit: impl FnMut(&str)) {
    if !key.is_ascii() || !EDIT_SOURCE_BYTES.contains(&key.len()) {
        return;
    }
    let bytes = key.as_bytes();
    for i in 0..bytes.len() - 1 {
        if !bytes[i].is_ascii_alphabetic() || !bytes[i + 1].is_ascii_alphabetic() {
            continue;
        }
        let mut candidate = key.to_owned();
        let removed = candidate.remove(i);
        if i > 0 && bytes[i - 1].is_ascii_alphabetic() {
            visit(&candidate);
        }
        if bytes[i] != bytes[i + 1] {
            candidate.insert(i + 1, removed);
            visit(&candidate);
        }
    }
}

pub(super) fn literal_extension(path: &str) -> Option<&str> {
    if path.contains([':', '\\', '*', '?', '[', ']'])
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return None;
    }
    Utf8Path::new(path).extension()
}

// Configured API calls intentionally support fewer languages than file detection.
pub(super) fn script_language(path: &str) -> Option<SupportLang> {
    match literal_extension(path)? {
        "py" => Some(SupportLang::Python),
        "js" => Some(SupportLang::JavaScript),
        _ => None,
    }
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
    fn configured_scripts_require_literal_paths_and_exact_extensions() {
        assert_eq!(script_language("game/menu.py"), Some(SupportLang::Python));
        assert_eq!(script_language("ui/menu.js"), Some(SupportLang::JavaScript));
        for path in [
            "menu.PY",
            "menu.JS",
            "menu.ts",
            "menu.json",
            "menu",
            ".py",
            "game/../menu.py",
            "./menu.js",
            "/menu.py",
            "game//menu.js",
            "C:menu.py",
            r"game\menu.js",
            "*.py",
            "menu?.js",
            "[ab].py",
            "menu].js",
        ] {
            assert_eq!(script_language(path), None, "{path}");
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
            assert_eq!(calls[0].first_argument(), FirstArgument::Other);
            assert!(!calls[1].matches_api("pad.press"));
            assert!(calls[1].matches_api("other.press"));
            let FirstArgument::Plain { content, .. } = calls[1].first_argument() else {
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
            assert_eq!(call.first_argument(), FirstArgument::Other, "{source}");
        }
    }

    #[test]
    fn first_argument_keeps_token_and_content_byte_ranges() {
        use FirstArgument::{Absent, Other, Plain};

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
                assert_eq!(call.first_argument(), expected, "{source}");
            }
        }
    }

    #[test]
    fn edit_budget_applies_to_the_source_in_either_direction() {
        let long = "abcdefgh".repeat(8);
        let swapped = long.replacen("bc", "cb", 1);
        let extra = long.replacen('b', "bb", 1);
        for (left, right, nearby) in [
            ("abcdefg", "acbdefg", false),
            ("abcdefgh", "acbdefgh", true),
            ("abcdefgh", "acdefgh", true),
            (&long, &swapped, true),
            (&long, &extra, false),
            ("éabcdef", "ébacdef", false),
            ("level_01", "level_10", false),
        ] {
            for (read, write) in [(left, right), (right, left)] {
                let reads = BTreeMap::from([(read.to_owned(), read.len())]);
                let writes = BTreeMap::from([(write.to_owned(), write.len())]);
                let expected = if nearby {
                    BTreeMap::from([(read, BTreeSet::from([write]))])
                } else {
                    BTreeMap::new()
                };
                assert_eq!(candidates(&reads, &writes), expected, "{read} -> {write}");
            }
        }
    }

    #[test]
    fn spelling_pairs_keep_both_directions_and_ties_for_callers() {
        let reads = [
            "jump_haevy",
            "harbour_flag",
            "harbor_flag",
            "chapter_01",
            "unrelated",
        ]
        .map(|key| (key.to_owned(), key.len()))
        .into();
        let writes = [
            "jump_heavy",
            "jump_haevyy",
            "harbor_flag",
            "harbour_flag",
            "chapter_02",
        ]
        .map(|key| (key.to_owned(), key.len()))
        .into();
        assert_eq!(
            candidates(&reads, &writes),
            BTreeMap::from([
                ("jump_haevy", BTreeSet::from(["jump_heavy", "jump_haevyy"])),
                ("harbour_flag", BTreeSet::from(["harbor_flag"])),
                ("harbor_flag", BTreeSet::from(["harbour_flag"])),
            ])
        );
    }
}
