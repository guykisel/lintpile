use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_smells::SmellsLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile-smells",
            about: "Standalone cross-language code smell checks (powered by lintpile)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let linter = SmellsLinter::load_configured(root, &cfg.linters.yaml)?;
            Ok(vec![
                Box::new(linter),
                Box::new(lintpile_smells::GodotLinter::new(cfg)),
                Box::new(lintpile_smells::StateKeysLinter::new(cfg)?),
                Box::new(lintpile_smells::IdentifierLinter::new(cfg)?),
            ])
        },
    )
}
