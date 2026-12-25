use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};
use lintpile_core::Linter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "lintpile",
            about: "Agent-first, vendoring-friendly static analysis & linting framework",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let mut linters: Vec<Box<dyn Linter>> = Vec::new();
            #[cfg(feature = "files")]
            {
                let files = lintpile_files::FilesLinter::new();
                #[cfg(feature = "yaml")]
                let files = files.with_path_examples(
                    "files:ast-path-examples-v2",
                    lintpile_smells::path_example_spans,
                );
                linters.push(Box::new(files));
            }

            #[cfg(feature = "arch")]
            linters.push(Box::new(lintpile_arch::ArchLinter::new()));

            #[cfg(feature = "unreal")]
            linters.push(Box::new(lintpile_unreal::UnrealLinter::new()));

            #[cfg(feature = "yaml")]
            if cfg.linters.yaml.enabled {
                let smells =
                    lintpile_smells::SmellsLinter::load_configured(root, &cfg.linters.yaml)?;
                linters.push(Box::new(smells));
                linters.push(Box::new(lintpile_smells::GodotLinter::new(cfg)));
                linters.push(Box::new(lintpile_smells::StateKeysLinter::new(cfg)?));
                linters.push(Box::new(lintpile_smells::IdentifierLinter::new(cfg)?));
            }

            if !cfg.linters.identifiers.is_empty()
                && (!cfg!(feature = "yaml") || !cfg.linters.yaml.enabled)
            {
                return Err(std::io::Error::other(
                    "linters.identifiers requires a build with the YAML linter enabled",
                )
                .into());
            }
            let _ = (root, cfg);
            Ok(linters)
        },
    )
}
