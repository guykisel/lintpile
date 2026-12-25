use std::collections::{HashMap, HashSet};

/// Inline suppression index parsed from comments in a source file.
///
/// Supported directives (inside any comment syntax):
/// - `lintpile-ignore[rule/id, other/rule]` — suppresses diagnostics on the same line
/// - `lintpile-ignore-next-line[rule/id]` — suppresses diagnostics on the next line
/// - `lintpile-ignore-file[rule/id]` — suppresses diagnostics for the entire file
/// - Use `*` to suppress all rules on that line/file.
#[derive(Debug, Default, Clone)]
pub struct SuppressionIndex {
    file_rules: HashSet<String>,
    line_rules: HashMap<usize, HashSet<String>>,
}

impl SuppressionIndex {
    /// Without a grammar, stop at the first non-comment line. Never search the body
    /// for comment prefixes that might belong to multiline literals.
    pub fn parse(text: &str) -> Self {
        let mut index = Self::default();
        for (idx, line) in text.lines().enumerate() {
            let line = line.trim_start();
            if line.is_empty() {
                continue;
            }
            let Some(comment) = ["//", "#", "--", ";"]
                .iter()
                .find_map(|prefix| line.strip_prefix(prefix))
            else {
                break;
            };
            if comment.trim_start().starts_with("lintpile-ignore") {
                index.add_comment(idx + 1, comment);
            }
        }
        index
    }

    /// Add one parser-identified comment with a one-based starting line.
    pub fn add_comment(&mut self, first_line: usize, comment: &str) {
        for (idx, line) in comment.lines().enumerate() {
            let line_num = first_line + idx;
            if let Some(rules) = extract_directive(line, "lintpile-ignore-file[") {
                self.file_rules.extend(rules);
            }
            if let Some(rules) = extract_directive(line, "lintpile-ignore-next-line[") {
                self.line_rules
                    .entry(line_num + 1)
                    .or_default()
                    .extend(rules);
            }
            if let Some(rules) = extract_directive(line, "lintpile-ignore[") {
                self.line_rules.entry(line_num).or_default().extend(rules);
            }
        }
    }

    /// Distinct file-wide grants, including the literal wildcard when present.
    pub fn file_rules(&self) -> impl Iterator<Item = &str> {
        self.file_rules.iter().map(String::as_str)
    }

    /// Distinct line grants by effective one-based target, not comment position.
    pub fn line_rules(&self) -> impl Iterator<Item = (usize, &str)> {
        self.line_rules
            .iter()
            .flat_map(|(&line, rules)| rules.iter().map(move |rule| (line, rule.as_str())))
    }

    pub fn is_suppressed(&self, rule_id: &str, line: Option<usize>) -> bool {
        if self.file_rules.contains("*") || self.file_rules.contains(rule_id) {
            return true;
        }
        if let Some(l) = line {
            if let Some(rules) = self.line_rules.get(&l) {
                if rules.contains("*") || rules.contains(rule_id) {
                    return true;
                }
            }
        }
        false
    }
}

fn extract_directive(line: &str, marker: &str) -> Option<Vec<String>> {
    let start = line.find(marker)? + marker.len();
    let rest = &line[start..];
    let end = rest.find(']')?;
    let inside = &rest[..end];
    let rules = inside
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    if rules.is_empty() {
        None
    } else {
        Some(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_and_next_line_suppressions() {
        let mut idx = SuppressionIndex::parse("// lintpile-ignore-file[files/no-bom]");
        idx.add_comment(2, "// lintpile-ignore[smells/no-unwrap]");
        idx.add_comment(3, "// lintpile-ignore-next-line[files/no-absolute-paths]");
        assert!(idx.is_suppressed("files/no-bom", Some(1)));
        assert!(idx.is_suppressed("smells/no-unwrap", Some(2)));
        assert!(!idx.is_suppressed("smells/no-unwrap", Some(3)));
        assert!(idx.is_suppressed("files/no-absolute-paths", Some(4)));
    }

    #[test]
    fn fallback_ignores_literals_and_unused_rules() {
        let idx = SuppressionIndex::parse(
            "# lintpile-ignore-file[unused]\nvalue = '''\n# lintpile-ignore-file[*]\n'''",
        );
        assert!(!idx.is_suppressed("other", Some(3)));
    }
}
