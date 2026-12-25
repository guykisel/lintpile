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

void test_tautology(int x) {
    // ruleid: smells/cpp-tautological-assert
    EXPECT_EQ(x, x);
    // ok: smells/cpp-tautological-assert
    EXPECT_EQ(x, 42);
    // ruleid: smells/cpp-tautological-assert
    ASSERT_EQ(x, x);
    // ruleid: smells/cpp-tautological-assert
    CHECK(x == x);
    // ruleid: smells/cpp-tautological-assert
    ASSERT_EQ(42, 42);
    // ok: smells/cpp-tautological-assert
    EXPECT_EQ(next(), next());
    // ok: smells/cpp-tautological-assert
    ASSERT_EQ(obj.value, obj.value);
    // ok: smells/cpp-tautological-assert
    CHECK(next() == next());
    // ok: smells/cpp-tautological-assert
    CHECK(x == y);
}

void TestLayouts() {
    // ruleid: smells/cpp-tautological-assert
    EXPECT_EQ /*gap*/ (n, n);
    // ok: smells/cpp-tautological-assert
    EXPECT_NE /*gap*/ (n, n);
}
