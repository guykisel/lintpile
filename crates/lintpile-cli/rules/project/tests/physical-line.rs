fn scan(source: &str) {
    // ruleid: project/physical-line-syntax
    for line in source.lines() { scan(line); }
    // ruleid: project/physical-line-syntax
    for (index, line) in source.lines().enumerate() { check(index, line); }
    // ok: project/physical-line-syntax
    for node in tree.walk() { let n = source.lines().count(); }
    // ruleid: project/physical-line-syntax
    for line in source.lines /* gap */ () { check(line); }
    // ok: project/physical-line-syntax
    for line in source.outlines() { check(line); }
    // ok: project/physical-line-syntax
    let count = source.lines().count();
    // ok: project/physical-line-syntax
    for node in tree.walk() { check(node); }
    // ok: project/physical-line-syntax
    let sample = "for line in source.lines() { scan(line); }";
}
