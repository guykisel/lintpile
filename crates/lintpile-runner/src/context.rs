//! Resolve evidence from the checkout without launching an engine or a VCS client.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    json::{Member, Object},
    Inventory, LintpileConfig,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Default, Serialize)]
pub struct Project {
    #[serde(skip)]
    pub(super) inputs: Vec<Utf8PathBuf>,
    #[serde(skip)]
    pub(super) unresolved_targets: BTreeSet<String>,
    detected_targets: BTreeMap<String, String>,
    unreal_descriptors: Vec<String>,
    engine_association: Option<String>,
    target_platforms: Vec<String>,
    warnings: Vec<String>,
}

fn read_small(path: &Utf8Path, inputs: &mut Vec<Utf8PathBuf>) -> Option<String> {
    descriptor(path, inputs).ok().flatten()
}

// None means the descriptor is absent. A present file we cannot interpret
// must not be mistaken for a project without that engine.
fn descriptor(path: &Utf8Path, inputs: &mut Vec<Utf8PathBuf>) -> Result<Option<String>, ()> {
    const LIMIT: u64 = 1024 * 1024;
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => return Err(()),
    };
    // Invalid or oversized evidence still belongs to the project.
    inputs.push(path.to_owned());
    if meta.len() > LIMIT {
        return Err(());
    }
    let mut text = String::new();
    fs::File::open(path)
        .map_err(|_| ())?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| ())?;
    if text.len() as u64 > LIMIT {
        return Err(());
    }
    Ok(Some(text.trim_start_matches('\u{feff}').to_owned()))
}

// Compare the releases used by gates, not editor channel suffixes or the
// distinct m_EditorVersionWithRevision field. One invalid version defeats inference.
fn unity_version(text: &str) -> Option<&str> {
    let mut versions = text
        .lines()
        .filter_map(|line| line.strip_prefix("m_EditorVersion:"))
        .map(lintpile_core::version::unity_release);
    let first = versions.next()??;
    versions.all(|v| v == Some(first)).then_some(first)
}

fn numeric_version(raw: &str) -> Option<String> {
    let parts: Vec<_> = raw.split('.').collect();
    ((2..=3).contains(&parts.len()) && parts.iter().all(|part| part.parse::<u32>().is_ok()))
        .then(|| raw.to_owned())
}

// Only consider complete single-line settings. A multiline description can
// contain section headers; a semicolon outside a string starts a comment.
fn setting_line<'a>(line: &'a str, quoted: &mut bool) -> Option<&'a str> {
    let continued = *quoted;
    let mut chars = line.char_indices();
    let mut content = line;
    while let Some((index, ch)) = chars.next() {
        match ch {
            '\\' if *quoted => {
                chars.next();
            }
            '"' => *quoted = !*quoted,
            ';' if !*quoted => {
                content = &line[..index];
                break;
            }
            _ => {}
        }
    }
    (!continued && !*quoted).then(|| content.trim())
}

fn godot_version(text: &str) -> Option<String> {
    let mut quoted = false;
    let mut section = None;
    let mut shorthand = None;
    let mut features = None;
    for line in text
        .lines()
        .filter_map(|line| setting_line(line, &mut quoted))
    {
        if let Some(header) = line.strip_prefix('[') {
            section = Some(header.strip_suffix(']')?.trim());
            shorthand = None;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // Godot joins the section and key with '/'. Retain Lintpile's
        // abbreviated config/features only for entirely sectionless inputs.
        match (section, key.trim_end()) {
            (Some("application"), "config/features") | (None, "application/config/features") => {
                features = Some(value);
            }
            (None, "config/features") => shorthand = Some(value),
            _ => {}
        }
    }
    let value = features.or(shorthand)?;
    let items = value
        .trim()
        .strip_prefix("PackedStringArray(")?
        .strip_suffix(')')?;
    numeric_version(items.trim_start().strip_prefix('"')?.split_once('"')?.0)
}

// Only an absent patch may default to zero. Keep invalid evidence
// distinct from not finding a source build at all.
fn build_version(build: &Object) -> Result<String, &'static str> {
    let number = |key| {
        build
            .member(key)
            .unique()
            .and_then(Value::as_u64)
            .ok_or(key)
    };
    let major = number("MajorVersion")?;
    let minor = number("MinorVersion")?;
    let patch = match build.member("PatchVersion") {
        Member::Absent => 0,
        Member::One(_) | Member::Repeated => number("PatchVersion")?,
    };
    Ok(format!("{major}.{minor}.{patch}"))
}

fn source_build(
    root: &Utf8Path,
    inputs: &mut Vec<Utf8PathBuf>,
) -> Result<Option<String>, &'static str> {
    for parent in root.ancestors() {
        let version_file = parent.join("Engine/Build/Build.version");
        if version_file.is_file() {
            let Some(build) =
                read_small(&version_file, inputs).and_then(|s| Object::parse(&s).ok())
            else {
                return Err("Build.version");
            };
            return build_version(&build).map(Some);
        }
        if parent.join(".git").exists() || parent.join(".p4config").exists() {
            break;
        }
    }
    Ok(None)
}

pub(super) fn is_input(path: &Utf8Path) -> bool {
    path == "ProjectSettings/ProjectVersion.txt"
        || path == "Engine/Build/Build.version"
        || path == "project.godot"
        || (path.components().count() == 1 && is_descriptor(path.as_std_path()))
}

fn is_descriptor(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("uproject"))
}

// Retain observed paths for context and output protection even when an
// error prevents us from proving that a visible descriptor is unique.
fn descriptors(
    entries: io::Result<impl Iterator<Item = io::Result<PathBuf>>>,
) -> (Inventory, Vec<Utf8PathBuf>) {
    let mut files = Vec::new();
    let Ok(entries) = entries else {
        return (Inventory::Partial, files);
    };
    let mut inventory = Inventory::Complete;
    for entry in entries {
        match entry {
            // A non-UTF-8 stem matters only for a possible descriptor.
            Ok(path) if !is_descriptor(&path) => {}
            Ok(path) => match Utf8PathBuf::from_path_buf(path) {
                Ok(path) => files.push(path),
                Err(_) => inventory = Inventory::Partial,
            },
            Err(_) => inventory = Inventory::Partial,
        }
    }
    files.sort();
    (inventory, files)
}

impl Project {
    fn unity(&mut self, root: &Utf8Path) {
        match descriptor(
            &root.join("ProjectSettings/ProjectVersion.txt"),
            &mut self.inputs,
        ) {
            Ok(None) => {}
            Ok(Some(ref text)) if let Some(version) = unity_version(text) => {
                self.detected_targets
                    .insert("unity".into(), version.to_owned());
            }
            _ => {
                self.unresolved_targets.insert("unity".into());
                self.warnings.push(
                    "Cannot infer Unity version. Check m_EditorVersion in ProjectSettings/ProjectVersion.txt \
                     for missing, invalid or conflicting values, or set targets.unity explicitly.".into()
                );
            }
        }
    }

    fn unreal(&mut self, root: &Utf8Path, (inventory, paths): (Inventory, Vec<Utf8PathBuf>)) {
        self.unreal_descriptors = paths
            .iter()
            .filter_map(|p| p.file_name().map(str::to_owned))
            .collect();
        let warning = match (inventory, paths.as_slice()) {
            (Inventory::Complete, []) => return,
            (Inventory::Complete, [path]) => return self.read_unreal(root, path),
            (Inventory::Complete, _) => "Multiple .uproject files.",
            (Inventory::Partial, _) => "Could not enumerate all .uproject files.",
        };
        self.inputs
            .extend(paths.into_iter().filter(|path| path.is_file()));
        self.unresolved_targets.insert("unreal".into());
        self.warnings
            .push(format!("{warning} Set targets.unreal explicitly."));
    }

    fn read_unreal(&mut self, root: &Utf8Path, path: &Utf8Path) {
        let Some(doc) = read_small(path, &mut self.inputs).and_then(|s| Object::parse(&s).ok())
        else {
            self.unresolved_targets.insert("unreal".into());
            self.warnings
                .push("Unreadable, oversized or invalid .uproject file.".into());
            return;
        };
        match doc.member("TargetPlatforms") {
            Member::One(Value::Array(platforms)) => {
                self.target_platforms = platforms
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
            }
            Member::Repeated => self
                .warnings
                .push("Repeated TargetPlatforms in .uproject. Ignoring platform list.".into()),
            Member::Absent | Member::One(_) => {}
        }
        match self.unreal_version(root, &doc) {
            Ok(Some(version)) => {
                self.detected_targets.insert("unreal".into(), version);
            }
            Ok(None) => self.warnings.push(
                "Unresolved Unreal version. Set targets.unreal to enable version-specific rules."
                    .into(),
            ),
            Err(field) => {
                self.unresolved_targets.insert("unreal".into());
                self.warnings.push(format!(
                    "Cannot infer Unreal version from {field}. Check for unreadable JSON, missing, invalid or repeated fields, or set targets.unreal explicitly."
                ));
            }
        }
    }

    fn unreal_version(
        &mut self,
        root: &Utf8Path,
        doc: &Object,
    ) -> Result<Option<String>, &'static str> {
        match doc.member("EngineAssociation") {
            Member::Absent => {}
            Member::One(Value::String(raw)) => {
                self.engine_association = Some(raw.clone());
                if !raw.trim().is_empty() {
                    return Ok(numeric_version(raw.trim()));
                }
            }
            Member::Repeated | Member::One(_) => return Err("EngineAssociation"),
        }
        source_build(root, &mut self.inputs)
    }
}

pub fn apply(root: &Utf8Path, config: &mut LintpileConfig) -> Project {
    let mut project = Project::default();
    if !config.workspace.detect_targets {
        return project;
    }
    let entries = fs::read_dir(root).map(|dir| dir.map(|entry| entry.map(|e| e.path())));
    project.unreal(root, descriptors(entries));
    project.unity(root);
    if let Some(text) = read_small(&root.join("project.godot"), &mut project.inputs)
        && let Some(version) = godot_version(&text)
    {
        project.detected_targets.insert("godot".into(), version);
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
    project.unresolved_targets.retain(|target| {
        !config
            .targets
            .keys()
            .any(|name| name.eq_ignore_ascii_case(target))
    });
    project
}

#[cfg(test)]
mod tests {
    use super::{godot_version, unity_version, Project};
    use camino::Utf8Path;
    use std::io;

    #[test]
    fn unreal_descriptor_failures_do_not_prove_absence_or_uniqueness() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let descriptor = root.join("Only.uproject");
        std::fs::write(
            &descriptor,
            r#"{"EngineAssociation":"5.5","TargetPlatforms":["Win64"]}"#,
        )?;
        let visible = || Ok(descriptor.as_std_path().to_owned());
        let failed = || Err(io::Error::other("directory entry"));
        for entries in [
            Err(io::Error::other("open")),
            Ok(vec![failed()]),
            Ok(vec![visible(), failed()]),
            Ok(vec![failed(), visible()]),
        ] {
            let mut project = Project::default();
            let has_visible = entries.as_ref().is_ok_and(|v| v.iter().any(Result::is_ok));
            project.unreal(root, super::descriptors(entries.map(Vec::into_iter)));
            assert!(project.detected_targets.is_empty());
            assert_eq!(project.target_platforms, [] as [String; 0]);
            assert!(project.unresolved_targets.contains("unreal"));
            assert!(project.warnings[0].contains("enumerate"));
            assert_eq!(project.inputs.len(), usize::from(has_visible));
            if has_visible {
                assert_eq!(project.unreal_descriptors, ["Only.uproject"]);
                assert_eq!(project.inputs, std::slice::from_ref(&descriptor));
            }
        }
        Ok(())
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn unreal_descriptor_extension_precedes_path_conversion() {
        use lintpile_core::Inventory;
        use std::ffi::OsString;
        use std::path::PathBuf;
        #[cfg(unix)]
        let stem = {
            use std::os::unix::ffi::OsStringExt;
            OsString::from_vec(vec![0xff])
        };
        #[cfg(windows)]
        let stem = {
            use std::os::windows::ffi::OsStringExt;
            OsString::from_wide(&[0xd800])
        };
        for (ext, expected) in [
            ("txt", Inventory::Complete),
            ("UPROJECT", Inventory::Partial),
        ] {
            let path = PathBuf::from(&stem).with_extension(ext);
            let (inventory, files) =
                super::descriptors(Ok([Ok(path), Ok("Game.uproject".into())].into_iter()));
            assert_eq!(inventory, expected);
            assert_eq!(files, ["Game.uproject"]);
        }
    }

    #[test]
    fn unity_requires_consistent_numeric_releases() {
        let current = "m_EditorVersion: 2022.3.5f1";
        let revision = "m_EditorVersionWithRevision: 2022.3.5f1 (123456abcdef)";
        assert_eq!(unity_version(revision), None);
        for (line, expected) in [
            (revision, Some("2022.3.5")),
            (current, Some("2022.3.5")),
            ("m_EditorVersion: 2022.3.5p2", Some("2022.3.5")),
            ("m_EditorVersion: 2019.4.0f1", None),
            ("m_EditorVersion: invalid", None),
        ] {
            for pair in [[line, current], [current, line]] {
                assert_eq!(unity_version(&pair.join("\r\n")), expected, "{pair:?}");
            }
        }
    }

    #[test]
    fn settings_inside_descriptions_and_comments_are_not_features() {
        let text = r#"[ application ] ; editor settings "
config/description="A 12\" screen; not a comment
[addons]
config/features=PackedStringArray(\"3.5\")
[audio]"
config/name="Run; Jump"
config/features = PackedStringArray( "4.3", "Mobile") ; build target
"#;
        assert_eq!(godot_version(text).as_deref(), Some("4.3"));
        assert_eq!(
            godot_version(&text.replace("[ application ]", "[other]")),
            None
        );
    }

    #[test]
    fn only_sectionless_projects_accept_the_shorthand() {
        let setting = "config/features=PackedStringArray(\"4.2\")";
        assert_eq!(godot_version(setting).as_deref(), Some("4.2"));
        assert_eq!(godot_version(&format!("{setting}\n[audio]")), None);
        let qualified = format!("application/{setting}\n[audio]");
        assert_eq!(godot_version(&qualified).as_deref(), Some("4.2"));
        assert_eq!(godot_version(&format!("[other]\n{qualified}")), None);
        assert_eq!(
            godot_version("[application]\nconfig/features=PackedStringArray(\"Mobile\")"),
            None
        );
    }
}
