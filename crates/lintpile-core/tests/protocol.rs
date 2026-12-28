//! Project rule consuming already decoded events, not stock policy.
use lintpile_core::protocol::{Rule, Step};

enum Phase {
    Begin,
    End,
    Progress,
}

const EFFECTS: Rule<(), Phase, &'static str> = Rule {
    transition: |state, event| match (state, event) {
        (None, Phase::Begin) => Step::Enter(()),
        (Some(()), Phase::Begin) => Step::Reject("effect already active"),
        (Some(()), Phase::End) => Step::Complete,
        (None, Phase::End) => Step::Reject("effect not active"),
        (_, Phase::Progress) => Step::Stay,
    },
    unfinished: |()| Some("effect still active at scene end"),
};

#[test]
fn interleaved_effects_keep_the_original_begin_until_closed() {
    use Phase::{Begin, End, Progress};
    let mut scene = EFFECTS.start();
    let events = [
        ("B", Begin),
        ("A", Begin),
        ("B", Progress),
        ("A", End),
        ("B", Begin),
        ("B", Begin),
        ("B", End),
        ("B", End),
    ];
    let hits: Vec<_> = events
        .into_iter()
        .enumerate()
        .filter_map(|(at, (key, event))| scene.observe(key, event, at))
        .map(|hit| (hit.key, hit.at, hit.previous, hit.reason))
        .collect();
    assert_eq!(
        hits,
        [
            ("B", 4, Some(0), "effect already active"),
            ("B", 5, Some(0), "effect already active"),
            ("B", 7, None, "effect not active"),
        ]
    );
    assert_eq!(scene.finish().count(), 0);
}

#[test]
fn a_gap_is_not_a_close_or_a_fresh_start() {
    let mut scene = EFFECTS.start();
    for (at, key) in ["C", "B", "A"].into_iter().enumerate() {
        assert!(scene.observe(key, Phase::Begin, at).is_none());
    }
    scene.invalidate("B");
    scene.invalidate("D");
    assert!(scene.observe("B", Phase::Begin, 3).is_none());
    assert!(scene.observe("D", Phase::End, 4).is_none());
    scene.reset(&"D");
    assert!(scene.observe("D", Phase::End, 5).is_some());
    let hits: Vec<_> = scene
        .finish()
        .map(|v| (v.key, v.at, v.previous, v.reason))
        .collect();
    assert_eq!(
        hits,
        [
            ("A", 2, None, "effect still active at scene end"),
            ("C", 0, None, "effect still active at scene end"),
        ]
    );
}

#[path = "../examples/release_plan.rs"]
mod release_plan;

#[test]
fn verification_expires_only_for_the_changed_artifact() {
    use lintpile_core::{FileContext, Inventory};
    let run = |input: &[u8]| {
        let ctx = FileContext::from_bytes("plan".into(), "plan".into(), input.to_vec());
        let hits = release_plan::check(&ctx);
        (ctx, hits)
    };
    assert_eq!(run(&[0xff]).1.inventory, Inventory::Partial);
    let (ctx, hits) =
        run("verify 🎮\r\nverify tools\r\nchange 🎮\r\npublish tools\r\npublish 🎮".as_bytes());
    assert_eq!(hits.inventory, Inventory::Complete);
    let hits = hits.diagnostics;
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit.message, "🎮: verify again after changes");
    assert_eq!(ctx.snippet(hit.location.span.unwrap()), Some("publish 🎮"));
    assert_eq!(
        ctx.snippet(hit.related[0].location.span.unwrap()),
        Some("change 🎮")
    );
    let repaired = run(b"change game\nverify game\npublish game\npublish game").1;
    assert_eq!(repaired.inventory, Inventory::Complete);
    assert_eq!(repaired.diagnostics.len(), 0);
    for input in [
        "unknown game\npublish game\npublish tools",
        "publish tools\n?\npublish other",
    ] {
        let partial = run(input.as_bytes()).1;
        assert_eq!(partial.inventory, Inventory::Partial);
        let hits = partial.diagnostics;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message, "tools: verify before publishing");
        assert_eq!(hits[0].related.len(), 0);
    }
}
