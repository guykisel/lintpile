use lintpile_core::values::Values;

#[test]
fn storage_aliases_follow_writes_not_reference_rebinding() {
    let mut frame = Values::new();
    frame.alias("p", "a");
    frame.alias("q", "p");
    assert_eq!(frame.get(&"q"), None);
    frame.set("a", 1);
    frame.copy_from("snapshot", &"q");
    frame.alias("p", "b");
    frame.set("p", 2);
    frame.set("q", 3);
    assert_eq!(frame.get(&"a"), Some(&3));
    assert_eq!(frame.get(&"b"), Some(&2));
    assert_eq!(frame.get(&"snapshot"), Some(&1));
    frame.invalidate(&"q");
    assert_eq!(frame.get(&"a"), None);
    assert_eq!(frame.get(&"p"), Some(&2));
    frame.copy_from("q", &"snapshot");
    assert_eq!(frame.get(&"a"), Some(&1));
    frame.copy_from("q", &"absent");
    assert_eq!(frame.get(&"a"), None);
}

#[test]
fn same_spelling_and_forked_states_do_not_share_facts() {
    let outer = (0, "mode");
    let inner = (1, "mode");
    let mut frame = Values::new();
    frame.set(outer, "release");
    frame.set(inner, "debug");
    let mut fork = frame.clone();
    fork.copy_from(inner, &outer);
    assert_eq!(fork.get(&inner), Some(&"release"));
    assert_eq!(frame.get(&inner), Some(&"debug"));
    assert_eq!(frame.get(&outer), Some(&"release"));
}

#[test]
fn symbolic_copy_preserves_position_and_rejects_incomplete_mappings() {
    assert!(Values::parameters([("a", 1), ("a", 2)]).is_none());
    let mut body = Values::parameters([("a", 1), ("b", 4)]).unwrap();
    body.copy_from("saved", &"b");
    body.copy_from("b", &"a");
    let call = body.forwarding(&"saved", 18).unwrap();
    assert_eq!(call.index(), 1);
    assert_eq!(call.declaration(), &4);
    assert_eq!(call.use_site(), &18);
    assert_eq!(call.select(&["bad", "good"]), Some(&"good"));
    assert_eq!(call.select(&[Some(1), None]), Some(&None));
    assert_eq!(call.select(&[1]), None);
    assert_eq!(call.select(&[1, 2, 3]), None);
    assert_eq!(body.forwarding(&"b", 21).unwrap().index(), 0);
    body.invalidate(&"saved");
    assert!(body.forwarding(&"saved", 24).is_none());
    assert!(body.forwarding(&"other", 27).is_none());
}
