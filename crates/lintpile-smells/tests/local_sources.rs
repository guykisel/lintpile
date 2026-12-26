use std::fs;

use camino::Utf8Path;
use lintpile_core::{collect_files_recursive, rule_sources, Linter};
use lintpile_smells::SmellsLinter;

#[test]
fn recursive_sources_keep_previous_layers_and_hash_only_selected_files() -> anyhow::Result<()> {
    let project = tempfile::tempdir()?;
    let root = project.path();
    fs::create_dir_all(root.join("rules/a"))?;
    let first = root.join("rules/a/x.YML");
    let last = root.join("rules/b.yaml");
    let previous = root.join("z.yaml");
    let ignored = root.join("rules/a/x.yaml.inc");
    fs::write(&last, "# last\n")?;
    fs::write(&first, "# first\n")?;
    fs::write(&ignored, "id: [")?;
    let mut files = vec![previous.clone()];
    collect_files_recursive(&root.join("rules"), &rule_sources::is_yaml, &mut files)?;
    assert_eq!(files, [previous, first, last.clone()]);

    let root = Utf8Path::from_path(root).expect("UTF-8 project");
    let load = || SmellsLinter::load_from_dirs(root, &["rules".into()]);
    let before = load()?;
    fs::write(ignored, "ignored")?;
    assert_eq!(before.cache_key(), load()?.cache_key());
    fs::write(last, "# changed\n")?;
    assert_ne!(before.cache_key(), load()?.cache_key());
    Ok(())
}
