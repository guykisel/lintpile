use anyhow::Result;
use camino::Utf8Path;
use lintpile_core::{Linter, LintpileConfig};

/// Construct the same feature-selected packs for embedded checks and the umbrella CLI.
pub fn stock_linters(root: &Utf8Path, cfg: &LintpileConfig) -> Result<Vec<Box<dyn Linter>>> {
    Ok(stock_registry(root, cfg)?.into_parts().0)
}

/// Keep the validated catalog for hosts that also list, test or run the checks.
pub fn stock_registry(
    root: &Utf8Path,
    cfg: &LintpileConfig,
) -> Result<lintpile_core::rule::RegisteredPacks> {
    Ok(lintpile_core::rule::RegisteredPacks::new(assemble(
        root, cfg,
    )?)?)
}

fn assemble(root: &Utf8Path, cfg: &LintpileConfig) -> Result<Vec<Box<dyn Linter>>> {
    let linters: Vec<Box<dyn Linter>> = vec![
        #[cfg(feature = "files")]
        {
            let files = lintpile_files::FilesLinter::new();
            #[cfg(feature = "yaml")]
            let files = files.with_path_examples(
                "files:ast-path-examples-v2",
                lintpile_smells::path_example_spans,
            );
            Box::new(files)
        },
        #[cfg(feature = "gamemaker")]
        Box::new(lintpile_gamemaker::GameMakerLinter),
        #[cfg(feature = "godot")]
        Box::new(lintpile_godot::GodotLinter::new(cfg)),
        #[cfg(feature = "arch")]
        Box::new(lintpile_arch::ArchLinter::new()),
        #[cfg(feature = "unreal")]
        Box::new(lintpile_unreal::UnrealLinter::new()),
    ];
    #[cfg(feature = "yaml")]
    {
        let mut linters = linters;
        linters.extend(lintpile_smells::configured_linters(root, cfg)?);
        Ok(linters)
    }
    #[cfg(not(feature = "yaml"))]
    {
        let _ = root;
        cfg.linters.validate_without_yaml()?;
        Ok(linters)
    }
}
