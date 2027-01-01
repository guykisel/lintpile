use std::process::ExitCode;

use lintpile_app::{run_registered, AppSpec};

fn main() -> ExitCode {
    run_registered(
        AppSpec {
            name: "lintpile",
            about: "Agent-first, vendoring-friendly static analysis & linting framework",
            version: env!("CARGO_PKG_VERSION"),
        },
        lintpile::stock_registry,
    )
}
