use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_core::Linter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit",
            about: "Agent-first, vendoring-friendly static analysis & linting framework",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let mut linters: Vec<Box<dyn Linter>> = Vec::new();
            #[cfg(feature = "files")]
            linters.push(Box::new(vetkit_files::FilesLinter::new()));

            #[cfg(feature = "arch")]
            linters.push(Box::new(vetkit_arch::ArchLinter::new()));

            #[cfg(feature = "unreal")]
            linters.push(Box::new(vetkit_unreal::UnrealLinter::new()));

            #[cfg(feature = "yaml")]
            if cfg.linters.yaml.enabled {
                let yaml_linter = vetkit_yaml::YamlRuleLinter::load_with_builtins(
                    root,
                    cfg.linters.yaml.use_builtins,
                    &cfg.linters.yaml.rule_dirs,
                )?;
                linters.push(Box::new(yaml_linter));
            }

            let _ = (root, cfg);
            Ok(linters)
        },
    )
}
