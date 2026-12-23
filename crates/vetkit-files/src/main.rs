use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_files::FilesLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit-files",
            about: "Standalone cross-platform file hygiene linter (powered by vetkit)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |_root, _cfg| Ok(vec![Box::new(FilesLinter::new())]),
    )
}
