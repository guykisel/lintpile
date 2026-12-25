use std::collections::BTreeMap;

/// Evaluates whether a configured target version (e.g. `"5.5"`, `"3.12.1"`, `"20"`)
/// satisfies a comma-separated requirement string (e.g. `">=5.4"`, `">=3.8, <4.0"`, `"<2020.2"`).
pub fn version_satisfies(actual: &str, requirement: &str) -> bool {
    let Some(actual_v) = parse_version_tuple(actual) else {
        return true;
    };
    requirement
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .all(|clause| clause_satisfies(actual_v, clause))
}

fn clause_satisfies(actual_v: (u64, u64, u64), clause: &str) -> bool {
    let (op, rhs_str) = split_operator(clause);
    let Some(rhs_v) = parse_version_tuple(rhs_str) else {
        return true;
    };
    match op {
        ">=" => actual_v >= rhs_v,
        "<=" => actual_v <= rhs_v,
        ">" => actual_v > rhs_v,
        "<" => actual_v < rhs_v,
        "!=" => actual_v != rhs_v,
        _ => actual_v == rhs_v,
    }
}

fn split_operator(clause: &str) -> (&'static str, &str) {
    const OPS: &[&str] = &[">=", "<=", "==", "!=", ">", "<", "="];
    for &op in OPS {
        if let Some(rest) = clause.strip_prefix(op) {
            return (op, rest.trim());
        }
    }
    ("==", clause)
}

/// Checks whether a rule's `requires` map is satisfied by `[targets]` in `lintpile.toml`.
///
/// Rules requiring a specific stack/engine key (e.g. `unreal: ">=5.4"`) are skipped if the
/// workspace explicitly configures a non-matching version; if the key is absent from `[targets]`,
/// language requirements default to active while engine-specific keys (`unreal`, `unity`, `godot`)
/// only activate when that engine target is configured.
pub fn targets_satisfy(
    configured: &BTreeMap<String, String>,
    requires: &BTreeMap<String, String>,
) -> bool {
    const ENGINE_KEYS: &[&str] = &["unreal", "unity", "godot", "bevy"];
    for (key, req) in requires {
        let lower_key = key.to_ascii_lowercase();
        let actual = configured
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&lower_key))
            .map(|(_, v)| v.as_str());
        match actual {
            Some(ver) if !version_satisfies(ver, req) => return false,
            None if ENGINE_KEYS.contains(&lower_key.as_str()) => return false,
            _ => {}
        }
    }
    true
}

fn parse_version_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?;
    let mut parts = cleaned.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse::<u64>().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse::<u64>().ok())?;
    Some((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_semver_and_language_version_bounds() {
        assert!(version_satisfies("5.5", ">=5.4"));
        assert!(!version_satisfies("5.3.2", ">=5.4"));
        assert!(version_satisfies("20", ">=17, <=23"));
        assert!(!version_satisfies("14", ">=17"));
        assert!(version_satisfies("2019.4", "<2020.2"));
        assert!(!version_satisfies("2022.3", "<2020.2"));
    }

    #[test]
    fn engine_requirements_gate_when_absent_language_reqs_default_open() {
        let mut targets = BTreeMap::new();
        targets.insert("python".into(), "3.12".into());

        let mut py_req = BTreeMap::new();
        py_req.insert("python".into(), ">=3.8".into());
        assert!(targets_satisfy(&targets, &py_req));

        let mut ue_req = BTreeMap::new();
        ue_req.insert("unreal".into(), ">=5.4".into());
        assert!(!targets_satisfy(&targets, &ue_req));

        targets.insert("unreal".into(), "5.5".into());
        assert!(targets_satisfy(&targets, &ue_req));
    }
}
