#[path = "../examples/finite_conditions.rs"]
mod example;

use example::{renderer, response, Target, Visit};
use lintpile_core::{
    condition::{and, not, or},
    coverage::Coverage::{self, Covered, Missing, Unknown},
    records::{inspect, Records},
    Inventory::{Complete, Partial},
};

fn check_ids<H, M>(result: &Records<u8, H, M>, expected: &[u8], closed_nonempty: bool) {
    let ids: Vec<_> = result.matches().iter().map(|w| w.id).collect();
    assert_eq!(ids, expected);
    let actual = match result.active() {
        Covered(hit) => Covered(hit.id),
        Missing(()) => Missing(()),
        Unknown => Unknown,
    };
    let decision = match expected.first() {
        Some(id) => Covered(*id),
        None if closed_nonempty => Missing(()),
        None => Unknown,
    };
    assert_eq!(actual, decision);
}

fn flag(bit: u8) -> impl Fn(u8) -> Coverage<()> {
    move |row| {
        if row & bit == 0 {
            Missing(())
        } else {
            Covered(())
        }
    }
}

fn compare<H, M>(domain: u8, check: impl Fn(u8) -> Coverage<H, M>, expected: u8) {
    let rows = (0..8)
        .rev()
        .filter(|id| domain & (1 << id) != 0)
        .map(|id| ((), id, id));
    let result = inspect(&(), Complete, rows, check);
    let ids: Vec<_> = (0..8)
        .filter(|id| domain & expected & (1 << id) != 0)
        .collect();
    check_ids(&result, &ids, domain != 0);
    assert!(result.complete());
    assert_eq!(
        result.contrary().len() + ids.len(),
        domain.count_ones() as usize
    );
}

#[test]
fn all_legal_subsets_against_independent_truth_tables() {
    // Bit i denotes ABC = i. A && C takes 101 and 111 before A || B.
    let earlier = |row| match and(flag(4), flag(1))(row) {
        Covered(((), ())) => Covered(()),
        Missing(()) => Missing(()),
        Unknown => Unknown,
    };
    for domain in 0..=u8::MAX {
        compare(domain, and(not(earlier), or(flag(4), flag(2))), 0b0101_1100);
        compare(domain, or(flag(4), flag(2)), 0b1111_1100);
        compare(domain, and(flag(4), not(flag(4))), 0);
        compare(domain, not(flag(4)), 0b0000_1111);
        compare(domain, and(or(flag(4), flag(2)), not(flag(4))), 0b0000_1100);
    }
}

fn target(id: u8) -> Target {
    Target {
        version: 1,
        id,
        desktop: id & 8 != 0,
        legacy: id & 4 != 0,
        server: id & 2 != 0,
        safe: Some(id & 1 != 0),
    }
}

#[test]
fn ordered_arms_match_direct_dispatch() {
    let rows: Vec<_> = (0..16).rev().map(target).collect();
    let expected: Vec<_> = rows
        .iter()
        .rev()
        .filter_map(|t| match (t.safe, t.desktop, t.legacy, t.server) {
            (Some(true), ..) => None,
            (_, true, true, false) => Some(t.id),
            _ => None,
        })
        .collect();
    let result = renderer(1, Complete, &rows);
    check_ids(&result, &expected, true);
    assert_eq!(expected, [12]);
    assert_eq!(result.matches()[0].evidence.id, 12);
    assert!(result
        .contrary()
        .iter()
        .any(|w| w.id == 13 && w.evidence == "earlier safe arm"));
}

#[test]
fn no_cross_target_or_version_witness() {
    let rows = [
        target(4),
        target(8),
        Target {
            version: 2,
            ..target(12)
        },
    ];
    check_ids(&renderer(1, Complete, &rows), &[], true);
    check_ids(&renderer(1, Partial, &rows), &[], false);
    check_ids(&renderer(3, Complete, &rows), &[], false);
    let uncertain = [
        Target {
            safe: None,
            ..target(13)
        },
        Target {
            safe: None,
            ..target(0)
        },
    ];
    let result = renderer(1, Complete, &uncertain);
    check_ids(&result, &[], false);
    assert_eq!(result.unknown(), [13]);
    assert_eq!(result.contrary()[0].id, 0);
}

#[test]
fn replay_gate_writes_before_independent_choices() {
    for mask in 0u8..8 {
        let mut visits = Vec::new();
        let mut expected = Vec::new();
        for path in 0..3 {
            if mask & (1 << path) == 0 {
                continue;
            }
            // Entry requires open. Paths preserve, clear, or clear then reopen.
            let mut open = true;
            for _ in 0..path {
                open = !open;
            }
            visits.push(Visit {
                menu: 1,
                path,
                gate_open: Some(open),
            });
            if path == 1 {
                expected.push(path);
            }
        }
        check_ids(&response(1, Complete, &visits), &expected, mask != 0);
    }
    let mut visits = [Some(false), None, Some(false), Some(false)].map(|gate_open| Visit {
        menu: 1,
        path: 0,
        gate_open,
    });
    visits[1].path = 1;
    visits[2].path = 2;
    let result = response(1, Complete, &visits);
    check_ids(&result, &[2], false);
    assert!(!result.complete());
    assert_eq!(result.ambiguous(), [0]);
    assert_eq!(result.unknown(), [1]);
    assert_eq!(result.matches()[0].evidence.gate_open, Some(false));
    check_ids(&response(1, Partial, &visits[2..3]), &[2], false);
}
