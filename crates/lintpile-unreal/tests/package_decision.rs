use camino::Utf8Path;
use lintpile_core::{
    coverage::Coverage::{Covered, Missing},
    distinctions::{preserves, Collision},
    Inventory::Complete,
};
use lintpile_unreal::uasset::rel_path_to_game_package;
use std::collections::BTreeMap;

#[test]
fn last_entry_preserves_precedence_but_not_provider_uniqueness() {
    // Distinct supplied providers, not a claim about either runtime mount.
    let project = "Content/X.uasset";
    let plugin = "Plugins/P/Content/X.uasset";
    let cases = BTreeMap::from([("both", vec![plugin, project]), ("project", vec![project])]);
    let providers = |paths: &[&'static str]| {
        paths
            .iter()
            .map(|&path| Some((rel_path_to_game_package(Utf8Path::new(path))?, path)))
            .collect::<Option<Vec<_>>>()
    };
    let index =
        |paths: &[&'static str]| Some(providers(paths)?.into_iter().collect::<BTreeMap<_, _>>());
    let unique = |paths: &[&str]| paths.len() == 1;
    assert_eq!(
        preserves(&cases, Complete, |paths| Some((
            index(paths)?,
            unique(paths)
        ))),
        Missing(Collision {
            observation: BTreeMap::from([("/Game/X".to_owned(), project)]),
            first: (&"both", false),
            second: (&"project", true),
        })
    );
    assert_eq!(
        preserves(&cases, Complete, |paths| Some((
            index(paths)?,
            *paths.last()?
        ))),
        Covered(())
    );
    assert_eq!(
        preserves(&cases, Complete, |paths| {
            Some((providers(paths)?, unique(paths)))
        }),
        Covered(())
    );
}
