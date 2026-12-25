use std::collections::BTreeMap;

type Version = (u64, u64, u64);

/// Return the first malformed clause, even if the target is not configured.
pub fn validate_requirement(requirement: &str) -> Result<(), &str> {
    for clause in requirement.split(',').map(str::trim) {
        parse_clause(clause).ok_or(clause)?;
    }
    Ok(())
}

/// Unknown project versions keep valid rules active. Invalid predicates never match.
pub fn version_satisfies(actual: &str, requirement: &str) -> bool {
    let actual = parse_version_tuple(actual);
    requirement.split(',').map(str::trim).all(|clause| {
        parse_clause(clause)
            .is_some_and(|(op, rhs)| actual.is_none_or(|value| clause_satisfies(value, op, rhs)))
    })
}

fn clause_satisfies(actual_v: Version, op: &str, rhs_v: Version) -> bool {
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

// Requirements use numeric comparison, not SemVer ordering. Check suffix syntax
// before dropping it so a typo cannot turn a malformed bound into a match.
fn parse_clause(clause: &str) -> Option<(&str, Version)> {
    let (op, rhs) = split_operator(clause);
    let mut numbers = rhs.strip_prefix('v').unwrap_or(rhs);
    for separator in ['+', '-'] {
        let Some((prefix, suffix)) = numbers.split_once(separator) else {
            continue;
        };
        numbers = prefix;
        if !suffix.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return None;
        }
    }
    if !numbers.bytes().all(|b| b.is_ascii_digit() || b == b'.') || numbers.split('.').count() > 3 {
        return None;
    }
    Some((op, parse_version_tuple(numbers)?))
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
            None if validate_requirement(req).is_err() => return false,
            _ => {}
        }
    }
    true
}

fn parse_version_tuple(raw: &str) -> Option<Version> {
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
    fn version_predicates_require_complete_clauses() {
        for invalid in [
            "",
            " ",
            ",5",
            "5,",
            "5,,6",
            "=>5.4",
            ">=5.4oops",
            "5.4.0.extra",
            ">=5.4, <<5",
            "vv5",
            "5..4",
            "5+",
            "5-a..b",
            "5+x+y",
            "5-a <6",
            "18446744073709551616",
        ] {
            assert!(!version_satisfies("5.4", invalid), "{invalid}");
            assert!(!version_satisfies("unknown", invalid), "{invalid}");
        }
        for valid in [
            "5.4",
            "= v5.4",
            "==5.4.0",
            ">=5, != 5.3, <6",
            "5.4-rc.1+build-2",
        ] {
            assert!(version_satisfies("5.4", valid), "{valid}");
        }
        assert!(version_satisfies("unknown", ">=5.4"));
        assert!(!version_satisfies("5.4", "!=5.4"));
    }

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
