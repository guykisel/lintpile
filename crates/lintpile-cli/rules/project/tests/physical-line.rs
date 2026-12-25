fn scan(source: &str) {
    // ruleid: project/physical-line-syntax
    for raw in source.split_inclusive('\n') { check(raw.trim()); }
    // ruleid: project/physical-line-syntax
    for line in source.lines() { scan(line); }
    // ruleid: project/physical-line-syntax
    for part in source.split('\n') { check(part); }
    // ruleid: project/physical-line-syntax
    for (index, line) in source.lines().enumerate() { check(index, line); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_terminator('\n') { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split("\n") { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_inclusive("\n") { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_terminator("\n") { check(raw); }
    // ok: project/physical-line-syntax
    for node in tree.walk() { let n = source.lines().count(); }
    // ruleid: project/physical-line-syntax
    for line in source.lines /* gap */ () { check(line); }
    // ruleid: project/physical-line-syntax
    for line in source.split /* gap */ ('\n') { check(line); }
    // ok: project/physical-line-syntax
    for line in source.outlines() { check(line); }
    // ok: project/physical-line-syntax
    let count = source.lines().count();
    // ok: project/physical-line-syntax
    for node in tree.walk() { check(node); }
    // ok: project/physical-line-syntax
    for token in source.split(',') { check(token); }
    // ok: project/physical-line-syntax
    let sample = "for line in source.lines() { scan(line); }";
}
