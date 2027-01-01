#[path = "../examples/readers.rs"]
pub mod readers;
use lintpile_core::{
    Inventory::{Complete, Partial},
    Location,
};
use lintpile_resolution::discovery::{
    Availability::{self, Hidden, Unknown, Visible},
    Projection, Reader,
    Selection::{self, Ambiguous, Found, Incomplete, Missing},
};
use readers::{
    metadata, player, project, roster,
    Access::{self, Directory, File, Resource, Resources, Ufs, Url},
    Target::{Android, Standalone, Web},
    ARCHER, LOGICAL, OTHER, PRESET, RAW, WARRIOR,
};
use std::collections::BTreeSet;

#[test]
fn conversion_changes_names_not_resource_identity() {
    for mask in 0..8 {
        let files = [
            ("archer.tres", ARCHER, mask & 1 != 0),
            ("warrior.tres", WARRIOR, mask & 2 != 0),
            ("budget.tres", OTHER, mask & 4 != 0),
        ];
        let rows = project(PRESET, &files).unwrap();
        let mut raw = Reader::new(&rows, Complete);
        let mut logical = Reader::new(&rows, Complete);
        let both = BTreeSet::from(["archer", "warrior"]);
        let expected = both
            .iter()
            .copied()
            .filter(|&id| {
                if id == "archer" {
                    mask & 1 == 0
                } else {
                    mask & 2 == 0
                }
            })
            .collect();
        assert_eq!(roster(&mut raw, RAW), Some(expected));
        assert_eq!(roster(&mut logical, LOGICAL), Some(both));
        if mask == 7 {
            assert!(raw.steps()[0]
                .rows
                .iter()
                .all(|r| r.name.ends_with(".tres.remap")));
            assert_eq!(raw.steps().len(), 1);
        }
    }
}

#[test]
fn unchanged_call_retains_filtered_sources_and_preset() {
    let assets = [
        ("archer.tres", ARCHER, false),
        ("warrior.tres", WARRIOR, false),
    ];
    let before = project(PRESET, &assets).unwrap();
    let after = project(
        &PRESET.replace("filter=\"\"", "filter=\"archer.tres\""),
        &assets,
    )
    .unwrap();
    let mut source = Reader::new(&before, Complete);
    let mut export = Reader::new(&after, Complete);
    assert_eq!(roster(&mut source, RAW).unwrap().len(), 2);
    assert_eq!(roster(&mut export, RAW), Some(["warrior"].into()));
    let i = source.first_difference(&export).unwrap();
    assert_eq!(i, 0);
    let step = &export.steps()[i];
    assert_eq!(step.at, source.steps()[0].at);
    assert_eq!(step.rows[0].sites[0].path, "archer.tres");
    assert!(step.rows[0].sites[0].span.is_some());
    assert_eq!(step.rows[0].sites[1].path, "export_presets.cfg");
    assert!(project("unknown", &assets).is_none());
    assert!(roster(&mut Reader::new(&before, Partial), RAW).is_none());
}

fn row(via: Access, name: &str, id: &str, availability: Availability) -> Projection<Access> {
    Projection {
        via,
        name: name.into(),
        provider: id.into(),
        key: name.into(),
        availability,
        sites: vec![Location::file("pack.cfg")],
    }
}

fn material<'a>(
    reader: &mut Reader<'a, Access>,
    selector: Access,
    guard: Access,
) -> Option<Selection<'a>> {
    let at = Location::file("theme.gd");
    let path = if reader.exists(selector, "active", at.clone())? {
        "active"
    } else {
        "fallback"
    };
    if !reader.exists(guard, path, at.clone())? {
        return Some(Missing);
    }
    Some(reader.first([(Resource, path, at)]))
}

#[test]
fn changing_the_last_guard_alone_can_select_the_wrong_material() {
    let rows = [
        row(File, "active", "A", Hidden),
        row(File, "fallback", "B", Hidden),
        row(Resource, "active", "A", Visible),
        row(Resource, "fallback", "B", Visible),
    ];
    for (selector, guard, expected) in [
        (File, File, Missing),
        (Resource, File, Missing),
        (File, Resource, Found("B")),
        (Resource, Resource, Found("A")),
    ] {
        assert_eq!(
            material(&mut Reader::new(&rows, Complete), selector, guard),
            Some(expected)
        );
    }
}

#[test]
fn reader_only_fix_skips_bad_access_but_does_not_recover_data() {
    for target in [Web, Android, Standalone] {
        for writer in [false, true] {
            let rows = metadata(target, writer);
            for skip in [false, true] {
                let mut reader = Reader::new(&rows, Complete);
                let result = player(&mut reader, target, skip);
                assert_eq!(
                    result,
                    if target == Web && !writer {
                        Missing
                    } else {
                        Found("metadata")
                    }
                );
                assert_eq!(
                    reader.steps()[0].via,
                    if target == Web && skip {
                        Resources
                    } else {
                        File
                    }
                );
                assert_eq!(
                    reader.steps().last().unwrap().via,
                    if target == Standalone {
                        File
                    } else {
                        Resources
                    }
                );
            }
            if target == Web && !writer {
                assert_eq!(
                    Reader::new(&rows, Complete).first([(
                        Url,
                        "BuildData.json",
                        Location::file("url.cs")
                    )]),
                    Found("metadata")
                );
            }
        }
    }
}

#[test]
fn stop_fallback_at_uncertainty_or_collision() {
    fn choose<'a>(reader: &mut Reader<'a, Access>) -> Selection<'a> {
        let at = Location::file("library.cpp");
        reader.first([(File, "settings", at.clone()), (Ufs, "settings", at)])
    }
    let mut rows = vec![
        row(File, "settings", "override", Unknown),
        row(Ufs, "settings", "packed", Visible),
    ];
    let mut uncertain = Reader::new(&rows, Complete);
    assert_eq!(choose(&mut uncertain), Incomplete);
    assert_eq!(uncertain.steps().len(), 1);
    rows[0].availability = Hidden;
    assert_eq!(choose(&mut Reader::new(&rows, Complete)), Found("packed"));
    rows[0].availability = Visible;
    rows.push(row(File, "settings", "override", Visible));
    assert_eq!(choose(&mut Reader::new(&rows, Complete)), Found("override"));
    rows.push(row(File, "settings", "duplicate", Visible));
    let mut conflicting = Reader::new(&rows, Complete);
    assert_eq!(
        conflicting.exists(File, "settings", Location::file("probe")),
        Some(true)
    );
    assert!(matches!(choose(&mut conflicting),Ambiguous(ids) if ids.len()==2));
}

#[test]
fn packaging_and_reader_must_agree() {
    for (file, expected) in [
        (Hidden, Missing),
        (Unknown, Incomplete),
        (Visible, Found("config")),
    ] {
        let rows = [
            row(File, "data.json", "config", file),
            row(Ufs, "data.json", "config", Visible),
        ];
        let mut reader = Reader::new(&rows, Complete);
        for (via, result) in [(File, expected), (Ufs, Found("config"))] {
            assert_eq!(
                reader.first([(via, "data.json", Location::file("reader.cpp"))]),
                result
            );
        }
    }
}

#[test]
fn compare_identity_and_attempt_order_not_evidence_order() {
    let left = [row(File, "x", "A", Visible), row(Ufs, "x", "B", Visible)];
    let right = [row(Ufs, "x", "B", Visible), row(File, "x", "C", Visible)];
    let mut a = Reader::new(&left, Complete);
    let mut b = Reader::new(&right, Complete);
    for r in [&mut a, &mut b] {
        assert_eq!(r.exists(File, "x", Location::file("use")), Some(true));
    }
    assert_eq!(a.first_difference(&b), None);
    assert_eq!(a.first([(File, "x", Location::file("use"))]), Found("A"));
    assert_eq!(a.first_difference(&b), Some(1));
    assert_eq!(b.first([(File, "x", Location::file("use"))]), Found("C"));
    assert_eq!(a.first_difference(&b), Some(1));
    let mut partial = Reader::new(&left, Partial);
    assert_eq!(
        partial.first([(File, "x", Location::file("use"))]),
        Incomplete
    );
    assert_eq!(partial.exists(Directory, "x", Location::file("use")), None);
}

#[test]
fn a_missing_alternative_changes_an_unchanged_reader() {
    let before = metadata(Web, true);
    let after = metadata(Web, false);
    let mut good = Reader::new(&before, Complete);
    let mut bad = Reader::new(&after, Complete);
    assert_eq!(player(&mut good, Web, false), Found("metadata"));
    assert_eq!(player(&mut bad, Web, false), Missing);
    // Both file guards fail. The first difference is the Resources probe.
    assert_eq!(good.first_difference(&bad), Some(1));
    assert_eq!(bad.steps()[1].rows[0].name, "BuildUploaderBuildData");
    assert_eq!(bad.steps()[1].rows[0].sites[0].path, "BuildSettings.cs");
    assert_eq!(bad.steps()[1].at.path, "BuildMetaData.cs");
}

#[test]
fn uncertain_listing_is_not_an_empty_directory() {
    let rows = [row(Directory, "maybe", "id", Unknown)];
    let mut reader = Reader::new(&rows, Complete);
    assert_eq!(
        reader.list(Directory, Location::file("reader"), |_| true),
        None
    );
    assert_eq!(
        reader.list(Directory, Location::file("reader"), |s| s == "other"),
        Some(BTreeSet::new())
    );
    assert!(project(
        PRESET,
        &[("same.tres", ARCHER, false), ("same.tres", WARRIOR, false)]
    )
    .is_none());
    assert!(project(
        PRESET,
        &[("a.tres", ARCHER, false), ("b.tres", ARCHER, false)]
    )
    .is_none());
}
