use std::process::ExitCode;

use lintpile_app::{run_app, AppSpec};

mod ability;
mod dialogue;
mod ember;

fn main() -> ExitCode {
    run_app(
        AppSpec {
            name: "studio-check",
            about: "Check Ember game projects",
            version: env!("CARGO_PKG_VERSION"),
        },
        |root, cfg| {
            let mut packs = lintpile_smells::configured_linters(root, cfg)?;
            let data = std::fs::read_to_string(root.join("ember.toml"))?;
            packs.push(Box::new(ember::Pack::load(data, cfg)?));
            Ok(packs)
        },
    )
}
