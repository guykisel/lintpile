use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::rust_command::{plain, CommandSite, Environment};

#[path = "../examples/commands.rs"]
mod commands;

#[test]
fn independent_policies_keep_the_right_launch_and_token() {
    commands::main();
    let text = commands::FIXTURES;
    assert_eq!(commands::risks(text), [73..79, 225..235]);
    let edited = text.replacen(".env_clear()", "", 1);
    assert_eq!(
        commands::risks(&edited)
            .iter()
            .map(|r| &edited[r.clone()])
            .collect::<Vec<_>>(),
        [r#""init""#, r#""init""#, r#""--global""#]
    );
    let quiet = r#"fn fixture(root:&Path){
        Command::new("git").current_dir(root).env_remove("GIT_DIR").env_remove("GIT_INDEX_FILE").env_remove("git_work_tree").arg("init").spawn();
        Command::new("git").current_dir(root).args(["diff","--cached"]).output();
        Command::new("sh").arg("git init").status();
        Command::new("git").args(["config","--local","user.name","Fixture"]).output();
        Command::new("git").args(["-c","user.name=Fixture","status"]).output();
        Command::new("git").arg(dynamic("config")).args(["--global","user.name","Fixture"]).status();
    }"#;
    assert_eq!(commands::risks(quiet), [] as [std::ops::Range<usize>; 0]);
}

#[test]
fn separate_children_and_last_override() {
    let source = r#"fn fixture(){
        std::process::Command::new("tool").current_dir("old")
          .arg("a").args(["b",/* gap */"c"]).arg("d").current_dir("new")
          .env("PROBE","first").env_remove("PROBE").env("PROBE","last").spawn();
        Command::new("tool").env("OTHER","ok").output();
        Command::new("tool").env("PROBE","first").env_clear().env("OTHER","ok").status();
        Command::new("tool").env_clear().env("PROBE",filtered).status();
        Command::new("tool").env_remove("PROBE").output();
    }"#;
    let ast = SupportLang::Rust.ast_grep(source);
    let sites = ast
        .root()
        .dfs()
        .filter_map(|n| CommandSite::from_node(&n))
        .collect::<Vec<_>>();
    assert_eq!(sites.len(), 5);
    let site = &sites[0];
    let mut real = std::process::Command::new("tool");
    real.current_dir("old")
        .arg("a")
        .args(["b", "c"])
        .arg("d")
        .current_dir("new");
    assert_eq!(
        plain(&site.program).unwrap(),
        real.get_program().to_str().unwrap()
    );
    assert_eq!(
        plain(site.directory.as_ref().unwrap()).unwrap(),
        real.get_current_dir().unwrap().to_str().unwrap()
    );
    assert!(site
        .arguments
        .iter()
        .map(|n| plain(n).unwrap())
        .eq(real.get_args().map(|arg| arg.to_str().unwrap())));
    assert!(sites[1].directory.is_none());
    let probe = |index: usize| sites[index].environment(|key| key == "PROBE");
    assert!(matches!(probe(0),Environment::Set(n) if n.text()==r#""last""#));
    assert!(matches!(probe(1), Environment::Inherited));
    assert!(matches!(probe(2),Environment::Absent(n) if &source[n.range()]=="env_clear"));
    assert!(matches!(probe(3),Environment::Set(n) if n.text()=="filtered" && plain(&n).is_none()));
    assert!(matches!(probe(4),Environment::Absent(n) if &source[n.range()]=="env_remove"));
    assert!(matches!(
        sites[4].environment(|k| k == "OTHER"),
        Environment::Inherited
    ));
}

#[test]
fn unknown_steps_are_not_defaults() {
    for chain in [
        r#"helper("git")"#,
        "builder",
        r#"Command::new("git").args(extra)"#,
        r#"Command::new("git").args(["init"; 2])"#,
        r#"Command::new("git").args([#[cfg(test)] "init"])"#,
        r#"Command::new("git").env_remove(key)"#,
        r#"Command::new("git").envs(vars)"#,
        r#"Command::new("git").env_remove("GIT\x5fDIR")"#,
        r#"Command::new("git").custom()"#,
        r#"Command::new("git").arg("init" + )"#,
    ] {
        let ast = SupportLang::Rust.ast_grep(format!("fn demo(){{ {chain}.status(); }}"));
        assert!(
            !ast.root()
                .dfs()
                .any(|n| CommandSite::from_node(&n).is_some()),
            "{chain}"
        );
    }
}
