use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile",
            about: "Agent-first, vendoring-friendly static analysis & linting framework",
            version: env!("CARGO_PKG_VERSION"),
        },
        lintpile::stock_linters,
    )
}
