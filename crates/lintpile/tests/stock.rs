use std::fs;

use lintpile::{ChangeScope, Check, Error, VcsSetting};

#[test]
fn factory_respects_the_selected_features() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let root = camino::Utf8Path::from_path(dir.path()).unwrap();
    let packs = lintpile::stock_linters(root, &lintpile_core::LintpileConfig::default())?;
    let names: Vec<_> = packs.iter().map(|p| p.name()).collect();
    let expected: &[&str] = &[
        #[cfg(feature = "files")]
        "files",
        #[cfg(feature = "gamemaker")]
        "gamemaker",
        #[cfg(feature = "godot")]
        "godot",
        #[cfg(feature = "arch")]
        "arch",
        #[cfg(feature = "unreal")]
        "unreal",
        #[cfg(feature = "yaml")]
        "yaml",
        #[cfg(feature = "yaml")]
        "state-keys",
        #[cfg(feature = "yaml")]
        "identifiers",
    ];
    assert_eq!(names, expected);
    Ok(())
}

#[test]
fn rejects_empty_or_conflicting_scopes_before_checking() -> Result<(), Error> {
    let check = || Check::new(".");
    assert!(check().run().is_err());
    assert!(check().paths(Vec::<String>::new()).is_err());
    assert!(check().paths(["hero.txt", ""]).is_err());
    assert!(check()
        .changes(VcsSetting::None, ChangeScope::Staged)
        .is_err());
    assert!(check()
        .paths(["hero.txt"])?
        .changes(VcsSetting::Git, ChangeScope::Staged)
        .is_err());
    assert!(check()
        .changes(VcsSetting::Git, ChangeScope::Staged)?
        .paths(["hero.txt"])
        .is_err());
    Ok(())
}

#[test]
fn unavailable_yaml_rejects_explicit_script_inventories() -> Result<(), Error> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_str().unwrap();
    // Exercise the disabled pack in default builds and the absent pack in reduced builds.
    let config = if cfg!(feature = "yaml") {
        "[linters.yaml]\nenabled=false\n"
    } else {
        ""
    };
    let path = temp.path().join("lintpile.toml");
    fs::write(&path, config)?;
    Check::new(root).run()?;
    for (section, fields) in [
        (
            "state_keys",
            "sources=['a.py']\nreaders=['read']\nwriters=['write']",
        ),
        (
            "identifiers",
            "catalog={path='a.json',field='id'}\ncalls=[{path='a.py',function='press'}]",
        ),
    ] {
        fs::write(
            &path,
            format!("{config}[linters.{section}.quest]\n{fields}\n"),
        )?;
        let error = Check::new(root).run().unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("linters.{section} requires")),
            "{error:#}"
        );
    }
    Ok(())
}

#[test]
fn required_yaml_cannot_disappear_in_a_reduced_host() -> Result<(), Error> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_str().unwrap();
    fs::write(
        temp.path().join("lintpile.toml"),
        "[linters.yaml]\nenabled=false\nrequired_rule_dirs=['studio']\n",
    )?;
    let error = Check::new(root).run().unwrap_err();
    assert!(
        error.to_string().contains("YAML rule options require"),
        "{error:#}"
    );
    Ok(())
}

#[cfg(feature = "files")]
#[test]
fn stock_check_returns_diagnostics_and_the_project_decision() -> Result<(), Error> {
    use lintpile::{Advisory, Enforcement, Gate, Severity};
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_str().unwrap();
    let file = temp.path().join("hero.txt");
    fs::write(&file, b"hero")?;
    fs::write(temp.path().join("studio.toml"), "[workspace]\ncache_dir='cache'\n[rules]\n'files/final-newline'='error'\n'unknown/typo'='off'\n")?;
    let check = || Check::new(root).config("studio.toml").paths(["hero.txt"]);
    let report = check()?.run()?;
    assert_eq!(report.unregistered_overrides, ["unknown/typo"]);
    assert_eq!(report.metrics.enforcement, Enforcement::Block);
    assert_eq!(report.diagnostics.len(), 1);
    let d = &report.diagnostics[0];
    assert_eq!(d.linter, "files");
    assert_eq!(d.rule_id, "files/final-newline");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.location.path, "hero.txt");
    assert_eq!(d.location.span, Some(lintpile_core::Span::new(4, 4)));
    let shadow = check()?
        .gate(Gate {
            shadow: true,
            ..Gate::default()
        })
        .run()?;
    assert_eq!(shadow.metrics.enforcement, Enforcement::Shadow);
    assert_eq!(shadow.advisories.get(&Advisory::Shadow), Some(&1));
    assert_eq!(fs::read(&file)?, b"hero");
    assert!(!temp.path().join("cache").exists());
    check()?.allow_cache().run()?;
    assert_eq!(check()?.allow_cache().run()?.metrics.cache_hits, 1);
    fs::write(file, b"hero\n")?;
    let clean = check()?.run()?;
    assert_eq!(clean.diagnostics.len(), 0);
    assert_eq!(clean.metrics.enforcement, Enforcement::Pass);
    Ok(())
}

#[cfg(feature = "files")]
#[test]
fn staged_and_explicit_checks_use_different_saved_inputs() -> Result<(), Error> {
    use std::process::Command;

    // Hooks can redirect both fixture setup and the in-process provider to the
    // caller's index. Isolate the whole test without mutating shared process state.
    const CHILD: &str = "LINTPILE_STOCK_GIT_FIXTURE";
    let temp = tempfile::tempdir()?;
    if std::env::var_os(CHILD).is_none() {
        let mut child = Command::new(std::env::current_exe()?);
        for (key, _) in std::env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
            {
                child.env_remove(key);
            }
        }
        let result = child
            // Git reads XDG ignore and attribute files even without global config.
            .env(CHILD, temp.path())
            .env("HOME", temp.path())
            .env("USERPROFILE", temp.path())
            .env("XDG_CONFIG_HOME", temp.path())
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", temp.path().join("no-global"))
            .env("GIT_TEMPLATE_DIR", temp.path())
            .env("GIT_CEILING_DIRECTORIES", temp.path().parent().unwrap())
            .args([
                "--exact",
                "staged_and_explicit_checks_use_different_saved_inputs",
            ])
            .output()?;
        assert!(result.status.success(), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        return Ok(());
    }
    // A stray marker in the parent environment must not bypass isolation.
    let home = std::env::var_os(CHILD).unwrap();
    for key in ["HOME", "USERPROFILE", "XDG_CONFIG_HOME", "GIT_TEMPLATE_DIR"] {
        assert_eq!(std::env::var_os(key).as_ref(), Some(&home), "{key}");
    }
    for (key, _) in std::env::vars_os() {
        let key = key.to_string_lossy().to_ascii_uppercase();
        assert!(
            !key.starts_with("GIT_")
                || matches!(
                    key.as_str(),
                    "GIT_ATTR_NOSYSTEM"
                        | "GIT_CONFIG_NOSYSTEM"
                        | "GIT_CONFIG_GLOBAL"
                        | "GIT_TEMPLATE_DIR"
                        | "GIT_CEILING_DIRECTORIES"
                )
        );
    }
    let root = temp.path().to_str().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    fs::write(temp.path().join("lintpile.toml"), "")?;
    fs::write(temp.path().join("hero.txt"), b"hero")?;
    git(&["add", "lintpile.toml", "hero.txt"]);
    fs::write(temp.path().join("hero.txt"), b"hero\n")?;
    fs::write(temp.path().join("other.txt"), b"other")?;
    let staged = Check::new(root)
        .changes(VcsSetting::Git, ChangeScope::Staged)?
        .run()?;
    assert_eq!(staged.diagnostics.len(), 1);
    assert_eq!(staged.diagnostics[0].location.path, "hero.txt");
    assert_eq!(staged.diagnostics[0].rule_id, "files/final-newline");
    let local = Check::new(root).paths(["hero.txt"])?.run()?;
    assert_eq!(local.diagnostics.len(), 0);
    let full = Check::new(root).run()?;
    assert_eq!(full.diagnostics.len(), 1);
    assert_eq!(full.diagnostics[0].location.path, "other.txt");
    Ok(())
}

#[test]
fn invalid_invocation_cannot_fall_back_to_a_parent_project() -> Result<(), Error> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(root.join("lintpile.toml"), "")?;
    let nested = root.join("game");
    fs::create_dir(&nested)?;
    let check = || Check::new(nested.to_str().unwrap()).run();
    check()?;
    fs::remove_dir(&nested)?;
    assert!(check().is_err());
    fs::write(&nested, b"not a directory\n")?;
    assert!(check().is_err());
    Ok(())
}

#[cfg(feature = "yaml")]
#[test]
fn catalog_identity_depends_on_the_loaded_packs_not_the_id_prefix() -> Result<(), Error> {
    let temp = tempfile::tempdir()?;
    let root = camino::Utf8Path::from_path(temp.path()).unwrap();
    fs::create_dir(root.join("rules"))?;
    fs::write(root.join("lintpile.toml"), "")?;
    fs::write(root.join("hero.py"), "report(1)\n")?;
    fs::write(root.join("rules/test.yaml"), "id: files/final-newline\nlanguage: Python\nseverity: error\nmessage: studio sentinel\nrule: {pattern: 'report($A)'}\n")?;
    let packs = lintpile::stock_linters(root, &lintpile_core::LintpileConfig::default());
    let check = Check::new(root).paths(["hero.py"])?.run();
    if cfg!(feature = "files") {
        for error in [packs.err().unwrap(), check.unwrap_err()] {
            let message = error.to_string();
            assert!(
                message.contains("files/final-newline") && message.contains("yaml"),
                "{message}"
            );
        }
    } else {
        assert!(!packs?.is_empty());
        assert_eq!(check?.diagnostics[0].message, "studio sentinel");
    }
    Ok(())
}
