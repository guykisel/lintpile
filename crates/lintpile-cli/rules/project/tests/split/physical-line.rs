fn scan(source: &str) {
    // ruleid: project/physical-line-syntax
    for raw in source.split_inclusive('\n') { check(raw.trim()); }
    // ruleid: project/physical-line-syntax
    for part in source.split('\n') { check(part); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_terminator('\n') { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split("\n") { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_inclusive("\n") { check(raw); }
    // ruleid: project/physical-line-syntax
    for raw in source.split_terminator("\n") { check(raw); }
    // ruleid: project/physical-line-syntax
    for line in source.split /* gap */ ('\n') { check(line); }
    // ok: project/physical-line-syntax
    for token in source.split(',') { check(token); }
}
