//! Reduced source fragments, not general `GDScript`, Godot or C# parsers.
//! One complete flat directory, recognized resources, no custom exporters.
use lintpile_core::{Inventory, Location, SourceSlice};
use lintpile_resolution::discovery::{
    Availability::{Hidden, Visible},
    Projection, Reader, Selection,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Directory,
    Resource,
    File,
    Resources,
    Url,
    Ufs,
}

pub const PRESET: &str = "export_filter=\"all_resources\"\nexclude_filter=\"\"";
pub const RAW: &str = "DirAccess.open(path)\nfile_name.ends_with(\".tres\")";
pub const LOGICAL: &str = "ResourceLoader.list_directory(path)";
pub const ARCHER: &str = "[gd_resource script_class=\"FighterTemplate\"]\ntemplate_id = \"archer\"";
pub const WARRIOR: &str =
    "[gd_resource script_class=\"FighterTemplate\"]\ntemplate_id = \"warrior\"";
pub const OTHER: &str = "[gd_resource script_class=\"Budget\"]";

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "replay the exact case-sensitive suffix test in the reader"
)]
fn resource_name(name: &str) -> bool {
    name.ends_with(".tres")
}

fn identity<'a>(name: &'a str, text: &'a str) -> Option<(&'a str, Location)> {
    if text == OTHER {
        return Some((name, Location::file(name)));
    }
    let id = text
        .strip_prefix("[gd_resource script_class=\"FighterTemplate\"]\ntemplate_id = \"")?
        .strip_suffix('"')?;
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let span = SourceSlice::new(text).find(&format!("\"{id}\""))?.span();
    Some((id, Location::file(name).with_span(span, None)))
}

/// A declared conversion plan per source file. Unknown settings, membership
/// or generated artifacts require abstention, not an empty directory.
pub fn project(preset: &str, assets: &[(&str, &str, bool)]) -> Option<Vec<Projection<Access>>> {
    let excluded = preset
        .strip_prefix("export_filter=\"all_resources\"\nexclude_filter=\"")?
        .strip_suffix('"')?;
    if !excluded.is_empty() && !assets.iter().any(|(name, _, _)| *name == excluded) {
        return None;
    }
    let mut rows = Vec::new();
    let mut names = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for &(name, text, converted) in assets {
        if name.starts_with('.')
            || !resource_name(name)
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || matches!(b, b'.' | b'_'))
            || !names.insert(name)
        {
            return None;
        }
        let (id, site) = identity(name, text)?;
        if !identities.insert(id) {
            return None;
        }
        for via in [Access::Directory, Access::Resource] {
            rows.push(Projection {
                via,
                key: name.into(),
                provider: id.into(),
                name: if via == Access::Directory && converted {
                    format!("{name}.remap")
                } else {
                    name.into()
                },
                availability: if name == excluded { Hidden } else { Visible },
                sites: vec![
                    site.clone(),
                    Location::file("export_presets.cfg"),
                    Location::file("project.godot"),
                ],
            });
        }
    }
    Some(rows)
}

pub fn roster<'a>(reader: &mut Reader<'a, Access>, call: &str) -> Option<BTreeSet<&'a str>> {
    let via = match call {
        RAW => Access::Directory,
        LOGICAL => Access::Resource,
        _ => return None,
    };
    let at = Location::file("roster.gd").with_span(SourceSlice::new(call).span(), None);
    let entries = reader.list(via, at, |name| {
        via == Access::Resource || resource_name(name)
    })?;
    let mut ids = BTreeSet::new();
    for entry in entries {
        let Selection::Found(id) =
            reader.first([(Access::Resource, entry.name, Location::file("roster.gd"))])
        else {
            return None;
        };
        // This fixture uses the filename as identity for non-fighters.
        if !resource_name(id) {
            ids.insert(id);
        }
    }
    Some(ids)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Standalone,
    Android,
    Web,
}

pub fn metadata(target: Target, web_resource: bool) -> Vec<Projection<Access>> {
    let streamed = target == Target::Standalone || (target == Target::Web && !web_resource);
    [
        (
            Access::File,
            "BuildData.json",
            streamed && target == Target::Standalone,
        ),
        (
            Access::Url,
            "BuildData.json",
            streamed && target == Target::Web,
        ),
        (Access::Resources, "BuildUploaderBuildData", !streamed),
    ]
    .map(|(via, name, available)| Projection {
        via,
        name: name.into(),
        key: "BuildData".into(),
        provider: "metadata".into(),
        availability: if available { Visible } else { Hidden },
        sites: vec![Location::file("BuildSettings.cs")],
    })
    .into()
}

pub fn player<'a>(
    reader: &mut Reader<'a, Access>,
    target: Target,
    skip_web_file: bool,
) -> Selection<'a> {
    let at = Location::file("BuildMetaData.cs");
    if !(skip_web_file && target == Target::Web) {
        match reader.exists(Access::File, "BuildData.json", at.clone()) {
            Some(true) => return reader.first([(Access::File, "BuildData.json", at)]),
            None => return Selection::Incomplete,
            Some(false) => {}
        }
    }
    reader.first([(Access::Resources, "BuildUploaderBuildData", at)])
}

pub fn main() {
    for converted in [false, true] {
        let assets = [
            ("archer.tres", ARCHER, converted),
            ("warrior.tres", WARRIOR, converted),
        ];
        if let Some(rows) = project(PRESET, &assets) {
            for call in [RAW, LOGICAL] {
                let mut reader = Reader::new(&rows, Inventory::Complete);
                println!(
                    "converted={converted} {call:?}: {:?}",
                    roster(&mut reader, call)
                );
            }
        }
    }
    for web_resource in [false, true] {
        let rows = metadata(Target::Web, web_resource);
        let mut reader = Reader::new(&rows, Inventory::Complete);
        println!(
            "WebGL Resources={web_resource}: {:?}",
            player(&mut reader, Target::Web, false)
        );
    }
}
