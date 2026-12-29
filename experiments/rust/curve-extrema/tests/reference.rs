use kurbo::{CubicBez, ParamCurve, ParamCurveExtrema};

// For (0,k,0,0), y(t) = 3kt(1-t)^2 peaks at t=1/3 with y=4k/9.
// Time reversal moves the peak. Value reflection makes it a minimum.
#[test]
fn narrow_peaks_and_tangent_contacts() {
    const TOLERANCE: f64 = 1e-12;
    for offset in -10..=10 {
        let k = 2.25 + f64::from(offset) / 10_000.0;
        for (b, c, expected_t) in [(k, 0.0, 1.0 / 3.0), (0.0, k, 2.0 / 3.0)] {
            for reflected in [false, true] {
                let y = |v: f64| if reflected { 1.0 - v } else { v };
                let curve = CubicBez::new((0.0, y(0.0)), (1.0, y(b)), (2.0, y(c)), (3.0, y(0.0)));
                let outside = |t| !(-TOLERANCE..=1.0 + TOLERANCE).contains(&curve.eval(t).y);
                let roots = curve.extrema();
                // An endpoint root can round just inside the interval. Check the
                // actual witness and the decision over all candidates, not their count.
                assert!(
                    roots.iter().any(|&t| {
                        (t - expected_t).abs() < TOLERANCE
                            && (curve.eval(t).y - y(4.0 * k / 9.0)).abs() < TOLERANCE
                    }),
                    "{curve:?}: {roots:?}"
                );
                assert_eq!(roots.into_iter().any(outside), offset > 0, "{curve:?}");
                assert!(!(0..=16).any(|i| outside(f64::from(i) / 16.0)));
            }
        }
    }
}
