fn demo(input: i32) -> i32 {
    // ruleid: smells/rust-dbg-macro
    let doubled = dbg!(input * 2);

    // ok: smells/rust-dbg-macro
    // ok: smells/rust-todo-macro, smells/rust-unimplemented-macro
    let clean = doubled + 1;
    // ruleid: smells/rust-dbg-macro
    let _pair = dbg!(1, 2);
    // ruleid: smells/rust-dbg-macro
    let _product = 2 * dbg!(1 + 2);
    if clean == 0 {
        // ruleid: smells/rust-unimplemented-macro
        unimplemented!();
    }

    if clean < 0 {
        // ruleid: smells/rust-todo-macro
        todo!("handle negative case")
    } else {
        clean
    }
}

#[test]
fn tautology_example() {
    let val = 42;
    // ruleid: smells/rust-tautological-assert
    assert_eq!(val, val);
    // ruleid: smells/rust-tautological-assert
    assert!(true);
    // ok: smells/rust-tautological-assert
    assert_eq!(val, 42);
    // ruleid: smells/rust-tautological-assert
    assert_ne!(val, val);
    // ok: smells/rust-tautological-assert
    assert_ne!(val, 0);
}

fn contains_value(values: &[u32], needle: u32) {
    // ruleid: smells/rust-manual-contains
    let _ = values.iter().any(|value| *value == needle);
    // ok: smells/rust-manual-contains
    let _ = values.iter().any(|value| *value > needle);
    // ok: smells/rust-manual-contains
    let _ = "values.iter().any(|value| *value == needle)";
    // ok: smells/rust-manual-contains
    // values.iter().any(|value| *value == needle)
}

fn layout() {
    // ruleid: smells/rust-dbg-macro
    dbg! /*gap*/ [value];
    // ok: smells/rust-dbg-macro
    other::dbg! /*gap*/ (value);
}
