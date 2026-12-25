//! Compare siblings within a single choice. A destination name alone is not
//! evidence: require a local assignment and an independent follow-up option.
use super::{is_conversation, Data, EndlessSkyConfig, NAME};
use lintpile_core::{Confidence, Diagnostic, Hint, RuleCategory, RuleMetadata, Severity};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const ID: &str = "endless-sky/sibling-choice-gate";

pub(super) fn metadata() -> RuleMetadata {
    RuleMetadata {
        id: ID.into(),
        linter: NAME.into(),
        name: "Choice tests a sibling's flag".into(),
        description:
            "Two options hide on the same flag despite separate assignments and follow-up options."
                .into(),
        category: RuleCategory::Correctness,
        default_severity: Severity::Warning,
        confidence: Confidence::Medium,
        fixable: false,
        tags: vec![NAME.into(), "dialogue".into()],
        requires: BTreeMap::from([(NAME.into(), ">=0.11, <0.12".into())]),
        docs_url: None,
    }
}

pub(super) fn check(data: &Data<'_>, policy: &EndlessSkyConfig) -> Vec<Diagnostic> {
    let mut children = vec![Vec::new(); data.rows.len()];
    for (i, row) in data.rows.iter().enumerate() {
        if let Some(parent) = row.parent {
            children[parent].push(i);
        }
    }
    let mut out = Vec::new();
    for (i, _) in data
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| is_conversation(data, row))
    {
        let nodes = &children[i];
        let sets = assignments(data, &children, nodes, policy);
        if sets.len() < 2 {
            continue;
        }
        for &n in nodes {
            if data.rows[n].tokens == ["choice"] {
                check_choice(data, &children, n, &sets, &mut out);
            }
        }
    }
    out
}

// A final cleanup before an unconditional exit cannot reset the choice on
// a return path. A later jump, condition or extra node invalidates this case.
fn terminal_cleanup(data: &Data<'_>, children: &[Vec<usize>], tail: &[usize]) -> bool {
    let [action, text] = tail else { return false };
    let [exit] = children[*text].as_slice() else {
        return false;
    };
    data.rows[*text].tokens.len() == 1
        && children[*exit].is_empty()
        && matches!(data.rows[*exit].tokens.as_slice(), ["decline" | "accept"])
        && children[*action].iter().all(|&i| {
            matches!(data.rows[i].tokens.as_slice(), ["clear", _]) && children[i].is_empty()
        })
}

// A label must lead directly to one simple set of its own name. Do not
// resolve duplicate labels, resets, shared assignments or expression writes.
fn assignments<'a>(
    data: &Data<'a>,
    children: &[Vec<usize>],
    nodes: &[usize],
    policy: &EndlessSkyConfig,
) -> BTreeMap<&'a str, usize> {
    let mut labels = BTreeSet::new();
    let mut exclude: BTreeSet<_> = policy
        .external_conditions
        .iter()
        .map(String::as_str)
        .collect();
    let mut sets = BTreeMap::new();
    for (pos, &n) in nodes.iter().enumerate() {
        match data.rows[n].tokens.as_slice() {
            ["label", key] => {
                if !labels.insert(*key) {
                    exclude.insert(key);
                }
            }
            ["action" | "apply"] => {
                if terminal_cleanup(data, children, &nodes[pos..]) {
                    continue;
                }
                let label = pos
                    .checked_sub(1)
                    .map(|i| data.rows[nodes[i]].tokens.as_slice());
                for &child in &children[n] {
                    match data.rows[child].tokens.as_slice() {
                        ["set", key]
                            if label == Some(&["label", *key][..])
                                && children[n].len() == 1
                                && children[child].is_empty() =>
                        {
                            sets.insert(*key, child);
                        }
                        ["clear" | "set", key]
                        | [key, "=" | "+=" | "-=" | "*=" | "/=" | "<?=" | ">?=" | "++" | "--", ..] =>
                        {
                            exclude.insert(key);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    sets.retain(|key, _| !exclude.contains(key));
    sets
}

struct Gate<'a> {
    target: &'a str,
    negative: Option<usize>,
    positive: Option<&'a str>,
}

fn gate<'a>(data: &Data<'a>, children: &[Vec<usize>], option: usize) -> Option<Gate<'a>> {
    let [first, second] = children[option].as_slice() else {
        return None;
    };
    let (jump, display) = if data.rows[*first].tokens == ["to", "display"] {
        (second, first)
    } else {
        (first, second)
    };
    let ["goto", target] = data.rows[*jump].tokens.as_slice() else {
        return None;
    };
    if data.rows[option].tokens.len() != 1
        || !children[*jump].is_empty()
        || data.rows[*display].tokens != ["to", "display"]
    {
        return None;
    }
    let mut gate = Gate {
        target,
        negative: None,
        positive: None,
    };
    for &test in &children[*display] {
        if !children[test].is_empty() {
            return None;
        }
        match data.rows[test].tokens.as_slice() {
            ["not", _] if gate.negative.is_none() => gate.negative = Some(test),
            ["has", key] if gate.positive.is_none() => gate.positive = Some(*key),
            [_, "==" | "<=" | "<" | ">=" | ">" | "!=", value] if value.parse::<i64>().is_ok() => {}
            _ => return None,
        }
    }
    Some(gate)
}

fn check_choice(
    data: &Data<'_>,
    children: &[Vec<usize>],
    choice: usize,
    sets: &BTreeMap<&str, usize>,
    out: &mut Vec<Diagnostic>,
) {
    let mut starters = BTreeMap::new();
    let mut followups = BTreeMap::new();
    for option in &children[choice] {
        let Some(gate) = gate(data, children, *option) else {
            continue;
        };
        let Some(test) = gate.negative else { continue };
        let duplicate = match gate.positive {
            Some(key) if key != gate.target && data.rows[test].tokens[1] == gate.target => {
                followups.insert(key, gate.target).is_some()
            }
            None => starters.insert(gate.target, test).is_some(),
            _ => false,
        };
        if duplicate {
            return;
        }
    }
    for (&target, &test) in &starters {
        let other = data.rows[test].tokens[1];
        let (Some(&next), Some(&other_next)) = (followups.get(target), followups.get(other)) else {
            continue;
        };
        if target == other
            || next == other_next
            || starters.contains_key(next)
            || starters.contains_key(other_next)
        {
            continue;
        }
        let (Some(&set), Some(&sibling), Some(&peer)) =
            (sets.get(target), sets.get(other), starters.get(other))
        else {
            continue;
        };
        if data.rows[peer].tokens[1] != other {
            continue;
        }
        let message = format!(
            "Choice leading to `{target}` tests `not {other}`, the same flag as its sibling"
        );
        out.push(
            Diagnostic::new(ID, NAME, Severity::Warning, message, data.location(&data.rows[test]))
                .with_confidence(Confidence::Medium)
                .with_related(data.location(&data.rows[set]), "This destination sets its own flag")
                .with_related(data.location(&data.rows[sibling]), "Sibling destination sets the tested flag")
                .with_related(data.location(&data.rows[peer]), "Sibling option checks the same flag")
                .with_hint(Hint::new("Check whether these choices should hide independently. A shared restriction may be intentional.")),
        );
    }
}
