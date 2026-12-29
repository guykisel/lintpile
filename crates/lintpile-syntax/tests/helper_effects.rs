use lintpile_core::{
    coverage::Coverage,
    effects::{Effect, Origin, Storage},
    first_use::Attribution,
    Inventory,
};

#[path = "../examples/helper_effects.rs"]
mod example;

const SOURCE: &str = "void encode(Config& c, Writer& w) {
    static auto quality = c.Read();
    w.Set(quality);
}
void render(Writer& out, Config& cfg) { encode(cfg, out); }
void publish(Writer& target, Config& cfg) { render(target, cfg); }";

#[test]
fn track_actuals_and_call_sites_across_two_wrappers() {
    let trace = example::analyze(SOURCE, &["publish"])
        .unwrap()
        .pop()
        .unwrap();
    let read = &trace.events()[0];
    assert_eq!(
        read.calls
            .iter()
            .map(|s| &SOURCE[s.start..s.end])
            .collect::<Vec<_>>(),
        ["render(target, cfg)", "encode(cfg, out)"]
    );
    assert_eq!(&SOURCE[read.site.start..read.site.end], "c.Read()");
    assert!(matches!(
        read.effect,
        Effect::Read {
            receiver: Storage::Caller(1),
            receiver_origin: Origin::Entry(1),
            cache: Some(_)
        }
    ));
    assert_eq!(trace.output(&0), Some(&Origin::Event(0)));
    assert_eq!(trace.events()[1].destination, Storage::Caller(0));
    let snapshot = SOURCE.replace("Config& c,", "Config c,");
    let traces = example::analyze(&snapshot, &["publish"]).unwrap();
    assert!(matches!(
        traces[0].events()[0].effect,
        Effect::Read {
            receiver: Storage::Local { .. },
            receiver_origin: Origin::Entry(1),
            ..
        }
    ));
    for name in ["out", "target", "w"] {
        let value = SOURCE.replace(&format!("Writer& {name}"), &format!("Writer {name}"));
        let private = example::analyze(&value, &["publish"])
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(private.output(&0), Some(&Origin::Entry(0)));
        assert!(matches!(
            private.events()[1].destination,
            Storage::Local { .. }
        ));
    }
}

#[test]
fn an_ineffective_output_can_still_warm_a_shared_read() {
    // Same leaf in one process. The first caller writes a copy. The second
    // needs the input edge, even though its read may only use a cached value.
    for storage in ["static ", ""] {
        let source = SOURCE.replace("static ", storage);
        let source =
            format!("{source}\nvoid prime(Writer target, Config& cfg) {{ render(target, cfg); }}");
        let mut credits = Attribution::new();
        let jobs = ["prime", "publish"];
        let traces = example::analyze(&source, &jobs).unwrap();
        assert_eq!(traces.len(), jobs.len());
        for (job, trace) in jobs.into_iter().zip(traces) {
            let read = &trace.events()[0];
            let Effect::Read { cache, .. } = read.effect else {
                unreachable!()
            };
            if let Some(slot) = cache {
                credits.once(slot, job, read.site);
            } else {
                credits.record(job, read.site);
            }
            assert_eq!(
                trace.output(&0) == Some(&Origin::Event(0)),
                job == "publish"
            );
        }
        let coverage = credits.coverage(&"publish", Inventory::Complete);
        if storage.is_empty() {
            assert!(matches!(coverage, Coverage::Covered(_)));
        } else {
            let Coverage::Missing(gap) = coverage else {
                unreachable!()
            };
            assert_eq!(gap.first_key, "prime");
        }
    }
}

#[test]
fn reject_unsupported_bodies_instead_of_assuming_the_last_call_runs() {
    for source in [
        SOURCE.replace("encode(cfg, out)", "encode(out, cfg)"),
        SOURCE.replace("encode(cfg, out)", "encode(cfg)"),
        SOURCE.replace("encode(cfg, out)", "unknown(cfg, out)"),
        SOURCE.replace("encode(cfg, out)", "render(out, cfg)"),
        SOURCE.replace("encode(cfg, out)", "skip(); encode(cfg, out)"),
        SOURCE.replace("w.Set", "if (c.Ready()) w.Set"),
        SOURCE.replace("w.Set", "w.Unknown"),
        SOURCE.replace("w.Set(quality);", "if(c.Read()) {}"),
        SOURCE.replace("Writer& w)", "Writer& w, ...)"),
        SOURCE.replace("void render(Writer& out", "void render(Writer& encode"),
        format!("{SOURCE}\n{SOURCE}"),
    ] {
        assert!(
            example::analyze(&source, &["publish"]).is_none(),
            "{source}"
        );
    }
}
