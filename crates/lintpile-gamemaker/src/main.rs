use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_gamemaker::GameMakerLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-gamemaker",
            about: "Standalone GameMaker linter (powered by lintpile)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(GameMakerLinter)]),
    )
}
