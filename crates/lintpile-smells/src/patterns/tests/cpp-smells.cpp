void risky();
void log_err();

void example() {
    try {
        risky();
    // ruleid: smells/cpp-empty-catch
    } catch (...) {}
    // ruleid: smells/cpp-empty-catch
    try { risky(); } catch (...) { ; }
    // ruleid: smells/cpp-empty-catch
    try { risky(); } catch (...) {
        ; ;
    }
    // ok: smells/cpp-empty-catch
    try { risky(); } catch (...) { ; log_err(); }
    // ok: smells/cpp-empty-catch
    try { risky(); } catch (...) { /* Optional cleanup. */ ; }

    try {
        risky();
    // ok: smells/cpp-empty-catch
    } catch (...) {
        log_err();
    }
}

void test_tautology(int x) {
    // ruleid: smells/cpp-tautological-assert
    EXPECT_EQ(x, x);
    // ok: smells/cpp-tautological-assert
    EXPECT_EQ(x, 42);
    // ok: smells/cpp-tautological-assert
    EXPECT_EQ(next(), next());
}

void TestLayouts() {
    // ruleid: smells/cpp-tautological-assert
    EXPECT_EQ /*gap*/ (n, n);
    // ok: smells/cpp-tautological-assert
    EXPECT_NE /*gap*/ (n, n);
}
