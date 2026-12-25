use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_unreal::UnrealLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-unreal",
            about: "Standalone Unreal Engine static analysis linter (INI, BuildGraph, C++ Cook, .uasset)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(UnrealLinter::new())]),
    )
}
