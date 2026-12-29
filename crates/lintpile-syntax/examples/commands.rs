//! Two policies for a known fixture function with a trusted temporary
//! directory binding and an ASCII-key Windows environment. Not shipped rules.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::rust_command::{plain, CommandSite, Environment};
use std::ops::Range;

pub const FIXTURES: &str = r#"
fn fixture(root: &Path) {
    Command::new("git").current_dir(root).arg("init").status();
    Command::new("git").current_dir(root).env_clear().arg("init").status();
    Command::new("git").current_dir(root).args(["config", "--global"]).arg("user.name").arg("Fixture").output();
    Command::new("git").env("GIT_CONFIG_GLOBAL", isolated).args(["config","--global","user.name","Fixture"]).output();
    Command::new("git").args(["config","--global","--get","user.name"]).output();
}
"#;

fn inherits(site: &CommandSite<'_>, key: &str) -> bool {
    matches!(
        site.environment(|name| name.eq_ignore_ascii_case(key)),
        Environment::Inherited
    )
}

/// The caller established the binding and entry environment; cwd alone
/// cannot cancel the hook's explicit repository or index.
fn init(site: &CommandSite<'_>, argv: &[&str]) -> bool {
    matches!(argv, ["init"] | ["init", "-q" | "--quiet"])
        && site
            .directory
            .as_ref()
            .is_some_and(|dir| dir.text() == "root")
        && ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"]
            .iter()
            .any(|key| inherits(site, key))
}

/// Narrow write shape, not a Git option parser. An explicit override
/// requires separate path evidence; do not infer that it is isolated.
fn global(site: &CommandSite<'_>, argv: &[&str]) -> bool {
    matches!(argv,["config","--global","user.name",value] if !value.starts_with('-'))
        && ["GIT_CONFIG_GLOBAL", "HOME", "XDG_CONFIG_HOME"]
            .iter()
            .all(|key| inherits(site, key))
}

pub fn risks(text: &str) -> Vec<Range<usize>> {
    let tree = SupportLang::Rust.ast_grep(text);
    let mut hits = Vec::new();
    for call in tree.root().dfs() {
        let Some(site) = CommandSite::from_node(&call) else {
            continue;
        };
        if plain(&site.program).as_deref() != Some("git") {
            continue;
        }
        let Some(literals) = site.arguments.iter().map(plain).collect::<Option<Vec<_>>>() else {
            continue;
        };
        let argv = literals.iter().map(String::as_str).collect::<Vec<_>>();
        if init(&site, &argv) {
            hits.push(site.arguments[0].range());
        }
        if global(&site, &argv) {
            hits.push(site.arguments[1].range());
        }
    }
    hits
}

pub fn main() {
    for range in risks(FIXTURES) {
        println!("{range:?}: {}", &FIXTURES[range.clone()]);
    }
}
