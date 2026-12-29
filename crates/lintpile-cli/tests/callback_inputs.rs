#[path = "../examples/callback_inputs.rs"]
mod policy;

fn check(body: &str) -> Result<(), String> {
    policy::check(
        &format!(
            "impl Linter for Pack {{
        fn check_file(&self) {{ self.eval(); }}
    }}
    impl Pack {{
        fn eval(&self) {{ {body} }}
        fn setup() {{ lintpile_core::rule_sources::layers(root, config); }}
    }}
    impl Other {{ fn eval(&self) {{ std::fs::read(path); }} }}"
        ),
        "pack.rs",
        "Pack",
    )
}

#[test]
fn setup_only_is_not_callback_reachability() {
    check("ctx.fs.read_bytes(path); other.eval();").unwrap();
    let problem = check("if enabled { Self::setup(); }").unwrap_err();
    for part in [
        "Pack::check_file -> Pack::eval (bytes ",
        " -> Pack::setup (bytes ",
        " -> lintpile_core::rule_sources::layers (bytes ",
    ] {
        assert!(problem.contains(part), "{problem}");
    }
}

#[test]
fn recognize_paths_and_require_callback_roots() {
    for body in [
        "std :: fs :: read(path);",
        "std::env::var_os(key);",
        "let _ = ::std::env::vars();",
    ] {
        assert!(check(body).unwrap_err().contains("possible host access"));
    }
    for text in [
        "",
        "impl Pack {fn check_file(&self){}}",
        "impl Linter for Pack {fn rules(){}}",
        "impl Linter for Pack {fn check_file(&self){}} impl Pack {fn check_file(&self){}}",
    ] {
        assert!(policy::check(text, "pack.rs", "Pack").is_err());
    }
}
