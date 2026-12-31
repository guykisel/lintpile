//! One leading metadata block drives target selection, example positions
//! and prefilter masking. Never restart inside source (including raw strings).
use super::{directive_line, exact, BTreeMap, BTreeSet, LintpileConfig};

#[derive(Default)]
pub(super) struct Header {
    lines: BTreeSet<usize>,
    overrides: BTreeMap<String, (String, String)>,
}

impl Header {
    pub(super) fn parse(lines: &[&str]) -> Self {
        let mut header = Self::default();
        for (index, line) in lines.iter().take(20).enumerate() {
            let line = directive_line(index, line).trim();
            if line.is_empty() {
                continue;
            }
            let Some(body) = comment(line) else { break };
            if ["ruleid:", "ok:", exact::MARKER]
                .iter()
                .any(|s| body.starts_with(s))
            {
                continue;
            }
            let Some(entries) = body.strip_prefix("lintpile-target:") else {
                break;
            };
            for (key, value) in entries.split(',').filter_map(|e| e.split_once('=')) {
                let (key, value) = (key.trim(), value.trim());
                if !key.is_empty() && !value.is_empty() {
                    header.lines.insert(index);
                    header
                        .overrides
                        .insert(key.to_ascii_lowercase(), (key.into(), value.into()));
                }
            }
        }
        header
    }

    pub(super) fn is_target(&self, index: usize) -> bool {
        self.lines.contains(&index)
    }

    pub(super) fn apply(&self, base: &LintpileConfig) -> LintpileConfig {
        let mut config = base.clone();
        if !self.overrides.is_empty() {
            config
                .targets
                .retain(|key, _| !self.overrides.contains_key(&key.to_ascii_lowercase()));
            config.targets.extend(self.overrides.values().cloned());
        }
        config
    }
}

fn comment(line: &str) -> Option<&str> {
    if let Some(block) = line.strip_prefix("/*") {
        let (body, rest) = block.split_once("*/")?;
        return rest.is_empty().then(|| body.trim_start());
    }
    ["//", "#", "--"]
        .iter()
        .find_map(|s| line.strip_prefix(s))
        .map(str::trim_start)
}
