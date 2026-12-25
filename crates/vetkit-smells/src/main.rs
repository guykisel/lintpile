use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_smells::SmellsLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit-smells",
            about: "Standalone cross-language code smell checks (powered by vetkit)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let linter = SmellsLinter::load_configured(root, &cfg.linters.yaml)?;
            Ok(vec![Box::new(linter)])
        },
    )
}
