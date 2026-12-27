void test_check(int x, int y) {
    // ruleid: smells/cpp-tautological-assert
    CHECK(x == x);
    // ok: smells/cpp-tautological-assert
    CHECK(next() == next());
    // ok: smells/cpp-tautological-assert
    CHECK(x == y);
}
