use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_unreal::UnrealLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit-unreal",
            about: "Standalone Unreal Engine static analysis linter (INI, BuildGraph, C++ Cook, .uasset)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(UnrealLinter::new())]),
    )
}
