//! Local rule definitions, not analyzed project inputs. Preserve configured layer
//! order and read one source at a time so the compiler can fail on the first error.
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::{collect_files_recursive, file_id::ConfigSuffix, YamlLinterConfig};

pub fn is_yaml(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(ConfigSuffix::from_extension)
        == Some(ConfigSuffix::Yaml)
}

/// A single entry in `rule_dirs`. Duplicate names are scoped to one layer.
pub struct Layer<'a> {
    pub configured: &'a Utf8Path,
    pub path: Utf8PathBuf,
    pub required: bool,
    root: &'a Path,
    files: Vec<PathBuf>,
}

pub struct Source {
    pub path: PathBuf,
    pub origin: String,
    pub text: String,
}

impl Layer<'_> {
    /// A source's project-relative or external path, before display normalization.
    pub fn policy_path<'a>(&self, path: &'a Path) -> &'a Path {
        path.strip_prefix(self.root).unwrap_or(path)
    }

    pub fn sources(&self) -> impl Iterator<Item = Result<Source>> + '_ {
        self.files.iter().map(|path| {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("failed to read YAML rule file `{}`", path.display()))?;
            Ok(Source {
                path: path.clone(),
                origin: self.policy_path(path).to_string_lossy().replace('\\', "/"),
                text,
            })
        })
    }
}

/// Validate required declarations before loading any configured layer. The host
/// decides whether the pack is enabled; embedded rules are not disk sources.
pub fn layers<'a>(
    root: &'a Utf8Path,
    config: &'a YamlLinterConfig,
) -> Result<impl Iterator<Item = Result<Layer<'a>>> + 'a> {
    for dir in &config.required_rule_dirs {
        ensure!(
            config.enabled && !dir.as_str().is_empty() && config.rule_dirs.contains(dir),
            "required YAML rule directory '{dir}' must be in rule_dirs with YAML enabled"
        );
    }
    Ok(config.rule_dirs.iter().map(move |dir| {
        let path = root.join(dir);
        let required = config.required_rule_dirs.contains(dir);
        ensure!(
            !required || path.is_dir(),
            "missing required YAML rule directory '{dir}'"
        );
        let mut files = Vec::new();
        if required || path.exists() {
            if path.is_file() {
                ensure!(is_yaml(path.as_std_path()), "expected YAML file: {path}");
                files.push(path.as_std_path().to_owned());
            } else {
                collect_files_recursive(path.as_std_path(), &is_yaml, &mut files)?;
            }
        }
        Ok(Layer {
            configured: dir,
            path,
            required,
            root: root.as_std_path(),
            files,
        })
    }))
}
