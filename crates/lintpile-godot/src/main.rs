use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_godot::GodotLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-godot",
            about: "Standalone Godot linter (powered by lintpile)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, cfg| Ok(vec![Box::new(GodotLinter::new(cfg))]),
    )
}
