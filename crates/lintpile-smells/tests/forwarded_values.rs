#[path = "../examples/forwarded_values.rs"]
mod example;

use lintpile_core::{FileContext, Inventory};

fn script(source: &str) -> FileContext {
    FileContext::from_bytes(
        "player.py".into(),
        "player.py".into(),
        source.as_bytes().to_vec(),
    )
}

#[test]
fn only_the_argument_selected_by_the_body_reaches_the_rule() {
    for (api, good, bad, rule, expected) in [
        ("press", "jump", "jupm", "studio/action", "'jupm'"),
        ("has_flag", "harbor", "harbour", "studio/flag", "harbour"),
    ] {
        for (a, b) in [(bad, good), (good, bad)] {
            for (parameter, selected) in [("first", a), ("second", b)] {
                let source = format!("# café\r\ndef route(first, second): return {api}({parameter})\r\nroute('{a}', '{b}')\r\n");
                let file = script(&source);
                let result = example::check(&file);
                assert_eq!(result.inventory, Inventory::Complete);
                assert_eq!(result.diagnostics.len(), usize::from(selected == bad));
                if let Some(hit) = result.diagnostics.first() {
                    assert_eq!(hit.rule_id, rule);
                    assert_eq!(file.snippet(hit.location.span.unwrap()), Some(expected));
                    let sites: Vec<_> = hit
                        .related
                        .iter()
                        .map(|r| r.location.span.unwrap().start)
                        .collect();
                    assert_eq!(
                        sites,
                        source
                            .match_indices(parameter)
                            .map(|(at, _)| at)
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}

#[test]
fn copied_key_keeps_its_literal_site_after_reassignment() {
    let file = script(
        "def route(a,b): return press(b)\nkey='jupm'\nsaved=key\nkey='jump'\nroute(key,saved)",
    );
    let result = example::check(&file);
    assert_eq!(result.inventory, Inventory::Complete);
    assert_eq!(result.diagnostics.len(), 1);
    let hit = &result.diagnostics[0];
    assert_eq!(file.snippet(hit.location.span.unwrap()), Some("'jupm'"));
    assert_eq!(
        file.snippet(hit.related[0].location.span.unwrap()),
        Some("saved")
    );
    assert_eq!(hit.related[0].location.line_col.unwrap().line, 5);
}

#[test]
fn unsupported_bindings_and_argument_shapes_abstain() {
    for source in [
        "def f(press): return press(press)\nf('bad')",
        "def f(x): return press(x)\npress='other'\nf('bad')",
        "def f(x): return press(x)\nf='other'\nf('bad')",
        "def f(x): return press(x)\ny='bad'\ny=unknown()\nf(y)",
        "def f(x): return press(x)\ny='bad',\nf(y)",
        "def f(x): return press(x)\nf(x='bad')",
        "def f(x): return press(x)\nf(*'bad')",
        "def f(x='bad'): return press(x)\nf()",
        "def f(*,x): return press(x)\nf('bad')",
        "def f(x): return press(x)\nf('bad', 'other')",
        "def f(x): return f(x)\nf('bad')",
        "def f(x): return press(x.lower())\nf('bad')",
        "def f(x): return press(x) if test else None\nf('bad')",
        "def f(x): x='jump'; return press(x)\nf('bad')",
        "@wrap\ndef f(x): return press(x)\nf('bad')",
        "async def f(x): return press(x)\nf('bad')",
        "def f(x): return press(x)\nf('bad'",
    ] {
        let result = example::check(&script(source));
        assert_eq!(result.inventory, Inventory::Partial, "{source}");
        assert_eq!(result.diagnostics.len(), 0, "{source}");
    }
}
