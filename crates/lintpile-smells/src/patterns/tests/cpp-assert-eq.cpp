void test_assert_eq(int x) {
    // ruleid: smells/cpp-tautological-assert
    ASSERT_EQ(x, x);
    // ruleid: smells/cpp-tautological-assert
    ASSERT_EQ(42, 42);
    // ok: smells/cpp-tautological-assert
    ASSERT_EQ(obj.value, obj.value);
}
