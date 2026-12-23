use std::collections::{HashMap, HashSet};

/// Inline suppression index parsed from comments in a source file.
///
/// Supported directives (inside any comment syntax):
/// - `vetkit-ignore[rule/id, other/rule]` — suppresses diagnostics on the same line
/// - `vetkit-ignore-next-line[rule/id]` — suppresses diagnostics on the next line
/// - `vetkit-ignore-file[rule/id]` — suppresses diagnostics for the entire file
/// - Use `*` to suppress all rules on that line/file.
#[derive(Debug, Default, Clone)]
pub struct SuppressionIndex {
    file_rules: HashSet<String>,
    line_rules: HashMap<usize, HashSet<String>>,
}

impl SuppressionIndex {
    pub fn parse(text: &str) -> Self {
        let mut index = Self::default();
        for (idx, line) in text.lines().enumerate() {
            let line_num = idx + 1;
            if let Some(rules) = extract_directive(line, "vetkit-ignore-file[") {
                index.file_rules.extend(rules);
            }
            if let Some(rules) = extract_directive(line, "vetkit-ignore-next-line[") {
                index
                    .line_rules
                    .entry(line_num + 1)
                    .or_default()
                    .extend(rules);
            }
            if let Some(rules) = extract_directive(line, "vetkit-ignore[") {
                index.line_rules.entry(line_num).or_default().extend(rules);
            }
        }
        index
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
        let src = "\
// vetkit-ignore-file[files/no-bom]
let x = 1; // vetkit-ignore[smells/no-unwrap]
// vetkit-ignore-next-line[files/no-absolute-paths]: intentional test path
let p = \"C:\\\\Users\\\\demo\";
";
        let idx = SuppressionIndex::parse(src);
        assert!(idx.is_suppressed("files/no-bom", Some(1)));
        assert!(idx.is_suppressed("smells/no-unwrap", Some(2)));
        assert!(!idx.is_suppressed("smells/no-unwrap", Some(3)));
        assert!(idx.is_suppressed("files/no-absolute-paths", Some(4)));
    }
}
