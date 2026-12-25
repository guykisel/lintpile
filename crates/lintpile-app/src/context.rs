//! Resolve evidence from the checkout without launching an engine or a VCS client.
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::LintpileConfig;
use serde::Serialize;
use serde_json::Value;

#[derive(Default, Serialize)]
pub(super) struct Project {
    detected_targets: BTreeMap<String, String>,
    unreal_descriptors: Vec<String>,
    engine_association: Option<String>,
    target_platforms: Vec<String>,
    warnings: Vec<String>,
}

fn read_small(path: &Utf8Path) -> Option<String> {
    const LIMIT: u64 = 1024 * 1024;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= LIMIT).then(|| text.trim_start_matches('\u{feff}').to_owned())
}

fn numeric_version(raw: &str) -> Option<String> {
    let parts: Vec<_> = raw.split('.').collect();
    ((2..=3).contains(&parts.len()) && parts.iter().all(|part| part.parse::<u32>().is_ok()))
        .then(|| raw.to_owned())
}

fn source_build(root: &Utf8Path) -> Option<String> {
    for parent in root.ancestors() {
        let version_file = parent.join("Engine/Build/Build.version");
        if version_file.is_file() {
            let build: Value = serde_json::from_str(&read_small(&version_file)?).ok()?;
            let major = build["MajorVersion"].as_u64()?;
            let minor = build["MinorVersion"].as_u64()?;
            let patch = build["PatchVersion"].as_u64().unwrap_or_default();
            return Some(format!("{major}.{minor}.{patch}"));
        }
        if parent.join(".git").exists() || parent.join(".p4config").exists() {
            break;
        }
    }
    None
}

pub(super) fn is_input(path: &Utf8Path) -> bool {
    path == "ProjectSettings/ProjectVersion.txt"
        || path == "Engine/Build/Build.version"
        || path == "project.godot"
        || (path.components().count() == 1
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("uproject")))
}

fn descriptors(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    let mut files: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Utf8PathBuf::from_path_buf(entry.path()).ok())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("uproject"))
        })
        .collect();
    files.sort();
    files
}

impl Project {
    fn unreal(&mut self, root: &Utf8Path) {
        let paths = descriptors(root);
        self.unreal_descriptors = paths
            .iter()
            .filter_map(|p| p.file_name().map(str::to_owned))
            .collect();
        let [path] = paths.as_slice() else {
            if paths.len() > 1 {
                self.warnings
                    .push("Multiple .uproject files. Set targets.unreal explicitly.".into());
            }
            return;
        };
        let Some(doc) = read_small(path)
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(Value::is_object)
        else {
            self.warnings
                .push("Unreadable, oversized or invalid .uproject file.".into());
            return;
        };
        self.engine_association = doc["EngineAssociation"].as_str().map(str::to_owned);
        if let Some(platforms) = doc["TargetPlatforms"].as_array() {
            self.target_platforms = platforms
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        let association = self
            .engine_association
            .as_deref()
            .unwrap_or_default()
            .trim();
        let version = if association.is_empty() {
            source_build(root)
        } else {
            numeric_version(association)
        };
        if let Some(version) = version {
            self.detected_targets.insert("unreal".into(), version);
        } else {
            self.warnings.push(
                "Unresolved Unreal version. Set targets.unreal to enable version-specific rules."
                    .into(),
            );
        }
    }
}

pub(super) fn apply(root: &Utf8Path, config: &mut LintpileConfig) -> Project {
    let mut project = Project::default();
    if !config.workspace.detect_targets {
        return project;
    }
    project.unreal(root);
    if let Some(text) = read_small(&root.join("ProjectSettings/ProjectVersion.txt")) {
        if let Some(version) = text
            .lines()
            .find_map(|line| line.strip_prefix("m_EditorVersion:"))
            .and_then(lintpile_core::version::unity_release)
        {
            project
                .detected_targets
                .insert("unity".into(), version.to_owned());
        }
    }
    if let Some(text) = read_small(&root.join("project.godot")) {
        if let Some(version) = text
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("config/features=PackedStringArray(\"")
            })
            .and_then(|value| numeric_version(value.split_once('"')?.0))
        {
            project.detected_targets.insert("godot".into(), version);
        }
    }
    for (key, version) in &project.detected_targets {
        if !config
            .targets
            .keys()
            .any(|name| name.eq_ignore_ascii_case(key))
        {
            config.targets.insert(key.clone(), version.clone());
        }
    }
    project
}
