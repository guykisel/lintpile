void risky();
void log_err();

void example() {
    try {
        risky();
    // ruleid: smells/cpp-empty-catch
    } catch (...) {}

    try {
        risky();
    // ok: smells/cpp-empty-catch
    } catch (...) {
        log_err();
    }
}

void unreal_stub() {
    // ruleid: smells/unreal-unimplemented-macro
    unimplemented();
}

void test_tautology(int x) {
    // ruleid: smells/cpp-tautological-assert
    EXPECT_EQ(x, x);
    // ok: smells/cpp-tautological-assert
    EXPECT_EQ(x, 42);
}
