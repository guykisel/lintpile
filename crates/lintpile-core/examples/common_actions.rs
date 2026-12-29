//! Two closed tables, not inferred player reactions or an updater.
use lintpile_core::{
    common_actions::{common, Case},
    coverage::Coverage,
    Inventory, SourceSlice, Span,
};
use std::collections::BTreeSet;

const ATTACKS: &str = "swing left right\nswing left jump\nswing right jump";
const MOVES: [&str; 3] = ["left", "right", "jump"];

type Attack = Case<(&'static str, bool), &'static str, Span>;

#[derive(Clone, Copy, Debug)]
pub enum Response {
    Chance,
    Guaranteed { signal_ms: Option<u32> },
}

/// Every attack has a caption. An optional second channel distinguishes
/// the third variant, but only if the signal arrives before commitment.
/// Unknown timing means we cannot supply the table at all.
pub fn attacks(response: Response) -> Result<Option<Vec<Attack>>, &'static str> {
    let Response::Guaranteed { signal_ms } = response else {
        return Ok(None);
    };
    let visible = signal_ms.ok_or("unknown cue timing")? <= 700 - 200;
    SourceSlice::new(ATTACKS)
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let mut fields = line.text().split_whitespace();
            Ok(Case {
                history: (fields.next().ok_or("missing caption")?, visible && i == 2),
                allowed: fields.collect(),
                evidence: line.span(),
            })
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

pub const ORDERS: [&str; 6] = ["ABC", "ACB", "BAC", "BCA", "CAB", "CBA"];

/// New pack A needs new B on target A, B needs C on B, C needs A on C.
/// Once selected, the entire order must work without consulting later cues.
pub fn releases<H>(observe: impl Fn(char) -> H) -> Vec<Case<H, &'static str, (char, char)>> {
    [('A', 'B'), ('B', 'C'), ('C', 'A')]
        .into_iter()
        .map(|(pack, dependency)| {
            let allowed = ORDERS
                .into_iter()
                .filter(|order| {
                    let mut installed = BTreeSet::new();
                    order.chars().all(|step| {
                        installed.insert(step);
                        !installed.contains(&pack) || installed.contains(&dependency)
                    })
                })
                .collect();
            Case {
                history: observe(pack),
                allowed,
                evidence: (pack, dependency),
            }
        })
        .collect()
}

pub fn main() -> Result<(), &'static str> {
    let moves = BTreeSet::from(MOVES);
    for response in [
        Response::Chance,
        Response::Guaranteed {
            signal_ms: Some(500),
        },
        Response::Guaranteed {
            signal_ms: Some(501),
        },
    ] {
        let Some(rows) = attacks(response)? else {
            continue;
        };
        let report = common(Some(&moves), &rows, Inventory::Complete).ok_or("invalid attacks")?;
        println!("{response:?}: {report:?}");
    }
    let orders = BTreeSet::from(ORDERS);
    let rows = releases(|target| target == 'C');
    let report = common(Some(&orders), &rows, Inventory::Complete).ok_or("invalid routes")?;
    for (is_c, result) in report {
        if let Coverage::Covered(routes) = result {
            println!("target C = {is_c}: {routes:?}");
        }
    }
    Ok(())
}
