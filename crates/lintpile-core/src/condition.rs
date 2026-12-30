//! Compose reusable checks before applying them. Pass shared input by reference
//! (or a tuple of references); the evidence can borrow from that input.
//! Use [`crate::RuleContext::matched`] on the final decision, not each operand.
use crate::coverage::Coverage;

/// Both independent checks must hold. A known blocker skips the second check.
/// An unknown first result still needs the second: it might rule out a match.
pub fn and<I: Copy, H, T, M>(
    left: impl Fn(I) -> Coverage<H, M>,
    right: impl Fn(I) -> Coverage<T, M>,
) -> impl Fn(I) -> Coverage<(H, T), M> {
    move |input| match left(input) {
        Coverage::Missing(reason) => Coverage::Missing(reason),
        first @ (Coverage::Covered(_) | Coverage::Unknown) => first.and(right(input)),
    }
}

/// Try independent alternatives in order, stopping at the first witness.
pub fn or<I: Copy, H, M>(
    left: impl Fn(I) -> Coverage<H, M>,
    right: impl Fn(I) -> Coverage<H, M>,
) -> impl Fn(I) -> Coverage<H, M> {
    move |input| match left(input) {
        hit @ Coverage::Covered(_) => hit,
        first @ (Coverage::Missing(_) | Coverage::Unknown) => first.or(right(input)),
    }
}

/// Run a dependent check only with a proven prerequisite. The continuation
/// owns the witness and can pass it on alongside its own evidence.
pub fn then<I: Copy, H, T, M>(
    prerequisite: impl Fn(I) -> Coverage<H, M>,
    next: impl Fn(I, H) -> Coverage<T, M>,
) -> impl Fn(I) -> Coverage<T, M> {
    move |input| match prerequisite(input) {
        Coverage::Covered(hit) => next(input, hit),
        Coverage::Missing(reason) => Coverage::Missing(reason),
        Coverage::Unknown => Coverage::Unknown,
    }
}

/// Exchange proof and refutation. An undecided exemption is not permission
/// to report, nor proof that the exemption applies.
pub fn not<I, H, M>(check: impl Fn(I) -> Coverage<H, M>) -> impl Fn(I) -> Coverage<M, H> {
    move |input| match check(input) {
        Coverage::Covered(hit) => Coverage::Missing(hit),
        Coverage::Missing(reason) => Coverage::Covered(reason),
        Coverage::Unknown => Coverage::Unknown,
    }
}
