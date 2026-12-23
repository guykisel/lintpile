use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_arch::ArchLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit-arch",
            about: "Standalone cross-language architecture & dependency boundary linter (powered by vetkit)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(ArchLinter::new())]),
    )
}
