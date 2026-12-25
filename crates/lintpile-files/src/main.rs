use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_files::FilesLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-files",
            about: "Standalone cross-platform file hygiene linter (powered by lintpile)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(FilesLinter::new())]),
    )
}
