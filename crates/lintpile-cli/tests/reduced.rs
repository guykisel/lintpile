#![cfg(not(feature = "yaml"))]

use std::{fs, process::Command};

#[test]
fn reduced_cli_requires_yaml_for_explicit_script_inventories() {
    let dir = tempfile::tempdir().unwrap();
    let identifiers = "[linters.identifiers.actions]\ncatalog={path='a.json',field='id'}\ncalls=[{path='a.py',function='press'}]\n";
    let quest =
        "[linters.state_keys.quest]\nsources=['a.py']\nreaders=['read']\nwriters=['write']\n";
    for (config, expected) in [
        ("", None),
        (identifiers, Some("linters.identifiers")),
        (quest, Some("linters.state_keys")),
    ] {
        fs::write(dir.path().join("lintpile.toml"), config).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_lintpile"))
            .current_dir(dir.path())
            .env_remove("LINTPILE_CONFIG")
            .env_remove("LINTPILE_RULE_DIRS")
            .arg("rules")
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(if expected.is_some() { 2 } else { 0 }),
            "{out:?}"
        );
        if let Some(section) = expected {
            assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("{section} requires")));
        }
    }
}
