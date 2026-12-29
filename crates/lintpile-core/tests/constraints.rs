use lintpile_core::{
    constraints::{
        solve,
        Bound::{self, *},
    },
    coverage::Coverage,
    Inventory::{Complete, Partial},
};

#[test]
fn compare_joint_bounds_and_their_certificates_against_enumeration() {
    // All variables have explicit domains. The oracle checks arithmetic
    // directly, without converting inequalities into graph edges.
    let domain = [
        Minimum(0, -1),
        Maximum(0, 1),
        Minimum(1, -1),
        Maximum(1, 1),
        Minimum(2, -1),
        Maximum(2, 1),
    ];
    let options = [
        Minimum(0, 1),
        Maximum(2, 0),
        delta(0, 1, -1),
        delta(1, 2, -1),
        delta(2, 0, 1),
        delta(2, 1, 0),
        delta(1, 0, -1),
        delta(0, 2, 0),
        delta(1, 1, -1),
        delta(0, 1, 1),
    ];
    let cases: Vec<_> = (-1..=1)
        .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z])))
        .collect();
    for mask in 0..(1 << options.len()) {
        let input: Vec<_> = domain
            .into_iter()
            .chain(
                options
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, b)| (mask & (1 << i) != 0).then_some(b)),
            )
            .enumerate()
            .map(|(i, b)| (b, i))
            .collect();
        let valid = |v: &[i128; 3]| {
            input.iter().all(|&(b, _)| match b {
                Minimum(k, n) => v[k] >= i128::from(n),
                Maximum(k, n) => v[k] <= i128::from(n),
                Difference { left, right, limit } => v[left] - v[right] <= i128::from(limit),
            })
        };
        match solve(&input, Complete) {
            Coverage::Covered(m) => assert!(valid(&[m[&0], m[&1], m[&2]]), "{mask}"),
            Coverage::Missing(c) => {
                assert!(!cases.iter().any(valid), "{mask}");
                // A valid proof cancels each variable, leaving 0 <= a negative sum.
                let mut coefficients = [0; 3];
                let mut sum = 0;
                for &index in std::iter::once(c.first).chain(c.rest) {
                    match input[index].0 {
                        Minimum(k, n) => {
                            coefficients[k] -= 1;
                            sum -= n;
                        }
                        Maximum(k, n) => {
                            coefficients[k] += 1;
                            sum += n;
                        }
                        Difference { left, right, limit } => {
                            coefficients[left] += 1;
                            coefficients[right] -= 1;
                            sum += limit;
                        }
                    }
                }
                assert_eq!(coefficients, [0; 3]);
                assert!(sum < 0);
            }
            Coverage::Unknown => panic!("complete system {mask}"),
        }
    }
}

fn delta(left: usize, right: usize, limit: i64) -> Bound<usize> {
    Difference { left, right, limit }
}

#[test]
fn preserve_exact_edges_excluding_parallel_and_downstream_declarations() {
    let input = [
        (delta(0, 1, 0), "loose"),
        (delta(0, 1, -1), "strict"),
        (delta(1, 0, 0), "back"),
        (delta(2, 0, -1), "tail"),
        (Minimum(3, 5), "other"),
    ];
    let Coverage::Missing(c) = solve(&input, Partial) else {
        panic!()
    };
    let mut sites = vec![*c.first];
    sites.extend(c.rest);
    sites.sort_unstable();
    assert_eq!(sites, ["back", "strict"]);
    assert_eq!(solve(&input[2..], Partial), Coverage::Unknown);
    assert_eq!(
        solve::<usize, ()>(&[], Complete),
        Coverage::Covered(std::collections::BTreeMap::new())
    );
}

#[test]
fn exact_limits_even_when_one_unit_is_below_floating_point_resolution() {
    let input = [
        (Minimum(0, i64::MAX), ()),
        (Maximum(0, i64::MAX), ()),
        (Maximum(1, i64::MIN), ()),
        (Minimum(1, i64::MIN), ()),
        (delta(2, 1, i64::MIN), ()),
    ];
    let Coverage::Covered(values) = solve(&input, Complete) else {
        panic!()
    };
    assert_eq!(values[&0], i128::from(i64::MAX));
    assert_eq!(values[&1], i128::from(i64::MIN));
    assert!(values[&2] <= 2 * i128::from(i64::MIN));
    assert!(matches!(
        solve(
            &[(Minimum(0, i64::MAX), ()), (Maximum(0, i64::MAX - 1), ())],
            Complete
        ),
        Coverage::Missing(_)
    ));
}

#[path = "../examples/constraints.rs"]
mod example;

#[test]
fn one_more_frame_and_a_redirected_channel_restore_feasibility() {
    use example::{check, Clip, Drop};
    use lintpile_core::Location;
    let mut clip = Clip {
        earliest: (4, Location::file("start")),
        latest: (15, Location::file("impact")),
        spacing: Location::file("timing"),
    };
    let mut drops = [("a", "b"), ("b", "c"), ("c", "a"), ("d", "e")].map(|(upper, lower)| Drop {
        upper,
        lower,
        site: Location::file(upper),
    });
    let result = check(&clip, &drops, Partial);
    assert_eq!(result.inventory, Partial);
    let [timing, water] = result.diagnostics.as_slice() else {
        panic!()
    };
    assert_eq!(timing.rule_id, "studio/anticipation");
    assert_eq!(timing.related.len(), 2);
    assert_eq!(water.rule_id, "studio/drainage");
    let mut sites = vec![water.location.path.as_str()];
    sites.extend(water.related.iter().map(|r| r.location.path.as_str()));
    assert!(matches!(
        sites.as_slice(),
        ["a", "b", "c"] | ["b", "c", "a"] | ["c", "a", "b"]
    ));
    clip.latest.0 += 1;
    drops[2].lower = "d";
    let quiet = check(&clip, &drops, Complete);
    assert_eq!(quiet.inventory, Complete);
    assert_eq!(quiet.diagnostics.len(), 0);
    assert_eq!(check(&clip, &drops, Partial).inventory, Partial);
}
