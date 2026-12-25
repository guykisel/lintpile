use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_arch::ArchLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-arch",
            about: "Standalone cross-language architecture & dependency boundary linter (powered by lintpile)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(ArchLinter::new())]),
    )
}
