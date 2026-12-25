// lintpile-target: unreal=5.5

void example() {
    // ruleid: smells/unreal-unimplemented-macro
    unimplemented();
    // ok: smells/unreal-unimplemented-macro
    implemented();
    // ok: smells/unreal-unimplemented-macro
    log("unimplemented()");
}
