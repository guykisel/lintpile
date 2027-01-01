use super::{check, FileContext, INVALID, STALE};
use serde_json::{json, Value};

fn retained() -> Value {
    let mut blocks = include_str!("../../../../docs/build-cache-trials.md")
        .split("```json")
        .skip(1)
        .map(|block| serde_json::from_str::<Value>(block.split_once("```").unwrap().0).unwrap());
    let mut trial = blocks.next().unwrap();
    trial["decision"] = blocks.next().unwrap();
    trial
}

fn assess(trial: &Value, rule: Option<&str>) -> String {
    let text = trial.to_string();
    let path = camino::Utf8PathBuf::from("art.lintpile-build-trial.json");
    let ctx = FileContext::from_bytes(path.clone(), path.clone(), text.as_bytes().to_vec());
    let result = check(&ctx, &text);
    assert_eq!(result.as_ref().map(|d| d.rule_id.as_str()), rule, "{trial}");
    if let Some(hit) = result {
        assert_eq!(hit.location.path, path);
        assert_eq!(hit.confidence, super::Confidence::High);
        assert!(hit.fix.is_none());
        return hit.hint.unwrap().message;
    }
    String::new()
}

#[test]
fn retained_output_requires_persistence_a_new_invocation_and_consumption() {
    let mut trial = retained();
    assert!(assess(&trial, Some(STALE)).contains("Regenerate"));
    for (field, bad) in [
        ("/decision/invocation", json!(" ")),
        ("/decision/invocation", json!("run1")),
        ("/decision/invocation", json!("run2")),
        ("/decision/invocation", json!("run3")),
        ("/decision/delivery/output", json!("other")),
        (
            "/decision/delivery",
            json!({"kind":"blocked","expected":"x"}),
        ),
        ("/decision/owner", json!("unknown")),
        ("/decision/guard", json!("other")),
        ("/warm/producer", json!("run4")),
        ("/warm/output", json!("other")),
    ] {
        let mut invalid = trial.clone();
        *invalid.pointer_mut(field).unwrap() = bad;
        assess(&invalid, Some(INVALID));
    }
    trial["decision"]["owner"] = json!("artist");
    assess(&trial, None);
    trial["decision"]["owner"] = json!("generator");
    trial["decision"]["delivery"] = json!({"kind":"unused"});
    assess(&trial, None);
    trial["decision"]["delivery"] = json!({"kind":"blocked","expected":"y"});
    assess(&trial, None);
    trial["decision"]
        .as_object_mut()
        .unwrap()
        .remove("delivery");
    assess(&trial, Some(INVALID));
}

#[test]
fn distinguish_circular_advisory_and_enforced_checks() {
    let mut trial = retained();
    let mut verify = |value, expected| {
        trial["decision"]["delivery"]["verification"] = value;
        assess(&trial, expected)
    };
    assert!(
        verify(json!({"kind":"destination","expected":"x"}), Some(STALE)).contains("destination")
    );
    verify(json!({"kind":"destination","expected":"y"}), Some(INVALID));
    let independent = |expected: &str, enforced| json!({"kind":"independent","expected":expected,"enforced":enforced});
    assert!(verify(independent("y", false), Some(STALE)).contains("Block consumption"));
    verify(independent("x", true), Some(INVALID));
    verify(independent("y", true), Some(INVALID));
    trial["clean"]["output"] = json!("x");
    trial["repeat"]["output"] = json!("x");
    trial["decision"]["delivery"]["verification"] = independent("x", true);
    assess(&trial, None);
}

#[test]
fn input_change_is_not_itself_a_stale_output() {
    let mut trial = retained();
    trial["decision"]["guard"] = json!("source_key");
    for factor in ["tool", "profile"] {
        trial["factor"] = json!(factor);
        assess(&trial, Some(STALE));
    }
    trial["factor"] = json!("source");
    assess(&trial, Some(INVALID));
    trial["decision"]["guard"] = json!("exists");
    assess(&trial, Some(STALE));
    for guard in ["byte_match", "validated_digest"] {
        trial["decision"]["guard"] = json!(guard);
        assess(&trial, Some(INVALID));
        let mut matched = trial.clone();
        matched["clean"]["output"] = json!("x");
        matched["repeat"]["output"] = json!("x");
        assess(&matched, None);
    }
}
