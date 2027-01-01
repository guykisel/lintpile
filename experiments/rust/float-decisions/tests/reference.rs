use rustc_apfloat::ieee::{Double, Single};
use rustc_apfloat::{Float, Round::NearestTiesToEven as NEAREST};

// All inputs and the exact residual are representable in the chosen format.
// The only rounding in question is the intermediate product 1 - epsilon^2.
fn check<F: Float>(exponent: i32, rounds_to_one: bool, bits: impl Fn(f64) -> u128) {
    let epsilon = 2_f64.powi(-exponent);
    let exact = -epsilon * epsilon;
    let convert = |x: f64| F::from_bits(bits(x));
    let a = convert(1.0 + epsilon);
    let b = convert(1.0 - epsilon);
    let c = convert(-1.0);
    let product = a.mul_r(b, NEAREST).value;
    let separate = product.add_r(c, NEAREST).value;
    let fused = a.mul_add_r(b, c, NEAREST).value;

    assert_eq!(fused.to_bits(), bits(exact));
    let expected = if rounds_to_one { F::ZERO } else { fused };
    assert_eq!(separate.to_bits(), expected.to_bits());
    assert_eq!((separate < F::ZERO) != (fused < F::ZERO), rounds_to_one);
}

#[test]
fn binary32_branch() {
    let bits = |x: f64| u128::from((x as f32).to_bits());
    check::<Single>(13, true, bits);
    check::<Single>(12, false, bits);
}

#[test]
fn binary64_branch() {
    let bits = |x: f64| u128::from(x.to_bits());
    check::<Double>(27, true, bits);
    check::<Double>(26, false, bits);
}
