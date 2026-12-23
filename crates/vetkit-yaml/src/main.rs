use std::process::ExitCode;

use vetkit_app::{run_app, AppSpec};
use vetkit_yaml::YamlRuleLinter;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "vetkit-smells",
            about: "Standalone multi-language structural YAML & AI code smells linter (powered by vetkit)",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let linter = YamlRuleLinter::load_with_builtins(
                root,
                cfg.linters.yaml.use_builtins,
                &cfg.linters.yaml.rule_dirs,
            )?;
            Ok(vec![Box::new(linter)])
        },
    )
}
