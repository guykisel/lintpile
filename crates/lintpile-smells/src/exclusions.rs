//! Delete one parsed guard at a time. Never traverse pattern data or metadata.
use super::SmellsLinter;
use lintpile_core::rule::ExclusionProbe;
use serde_yaml::Value;

const LIMIT: usize = 16;

#[derive(Clone, Copy)]
enum Step<'a> {
    Key(&'a str),
    Arm(usize),
}

type Path<'a> = Vec<Step<'a>>;

pub(super) fn probes(doc: &Value) -> Vec<ExclusionProbe> {
    let mut paths = Vec::new();
    collect(
        &doc["rule"],
        false,
        &mut vec![Step::Key("rule")],
        &mut paths,
    );
    for group in ["utils", "constraints"] {
        if let Some(entries) = doc[group].as_mapping() {
            for (key, node) in entries {
                if let Some(name) = key.as_str() {
                    let mut path = vec![Step::Key(group), Step::Key(name)];
                    collect(node, false, &mut path, &mut paths);
                }
            }
        }
    }
    let mut probes: Vec<_> = paths
        .iter()
        .take(LIMIT)
        .map(|path| {
            let mut variant = doc.clone();
            let predicate = remove(&mut variant, path);
            match serde_yaml::to_string(&variant)
                .ok()
                .and_then(|text| SmellsLinter::from_yaml_str(&text).ok())
            {
                Some(linter) => ExclusionProbe::Variant {
                    predicate,
                    linter: Box::new(linter),
                },
                None => ExclusionProbe::Invalid(predicate),
            }
        })
        .collect();
    if paths.len() > LIMIT {
        probes.push(ExclusionProbe::Budget(LIMIT));
    }
    probes
}

fn collect<'a>(node: &'a Value, guarded: bool, path: &mut Path<'a>, paths: &mut Vec<Path<'a>>) {
    if paths.len() > LIMIT {
        return;
    }
    if let Some(child) = node.get("not") {
        // A standalone negated arm is removed by the parent, not left as {}.
        let standalone = matches!(path.last(), Some(Step::Arm(_)))
            && node.as_mapping().is_some_and(|map| map.len() == 1);
        path.push(Step::Key("not"));
        if !standalone {
            paths.push(path.clone());
        }
        collect(child, true, path, paths);
        path.pop();
    }
    for key in ["all", "any"] {
        if let Some(arms) = node[key].as_sequence() {
            path.push(Step::Key(key));
            collect_arms(arms, guarded, path, paths);
            path.pop();
        }
    }
    for key in ["has", "inside", "precedes", "follows"] {
        if let Some(child) = node.get(key) {
            path.push(Step::Key(key));
            collect(child, guarded, path, paths);
            path.pop();
        }
    }
}

fn collect_arms<'a>(
    arms: &'a [Value],
    guarded: bool,
    path: &mut Path<'a>,
    paths: &mut Vec<Path<'a>>,
) {
    for (index, arm) in arms.iter().enumerate() {
        if paths.len() > LIMIT {
            break;
        }
        path.push(Step::Arm(index));
        let negated =
            arm.get("not").is_some() && arm.as_mapping().is_some_and(|map| map.len() == 1);
        if guarded || negated {
            paths.push(path.clone());
        }
        collect(arm, guarded, path, paths);
        path.pop();
    }
}

fn remove(mut node: &mut Value, path: &[Step<'_>]) -> String {
    use std::fmt::Write;
    let mut label = String::new();
    for (i, step) in path.iter().enumerate() {
        let last = i + 1 == path.len();
        match *step {
            Step::Key(key) => {
                append_key(&mut label, key, i);
                if last {
                    if let Some(map) = node.as_mapping_mut() {
                        map.remove(Value::from(key));
                    }
                    break;
                }
                node = &mut node[key];
            }
            Step::Arm(index) => {
                let _ = write!(label, "[{}]", index + 1);
                if last {
                    if let Some(arms) = node.as_sequence_mut() {
                        arms.remove(index);
                    }
                    break;
                }
                node = &mut node[index];
            }
        }
    }
    label
}

fn append_key(label: &mut String, key: &str, depth: usize) {
    use std::fmt::Write;
    if depth == 1 && label != "rule" {
        let _ = write!(label, "[{key:?}]");
    } else {
        if depth > 0 {
            label.push('.');
        }
        label.push_str(key);
    }
}
