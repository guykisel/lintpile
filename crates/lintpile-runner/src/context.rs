//! Resolve evidence from the checkout without launching an engine or a VCS client.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    json::{Member, Object},
    LintpileConfig,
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

    fn unreal(&mut self, root: &Utf8Path) {
        let paths = descriptors(root);
        self.unreal_descriptors = paths
            .iter()
            .filter_map(|p| p.file_name().map(str::to_owned))
            .collect();
        let [path] = paths.as_slice() else {
            if paths.len() > 1 {
                // The set of descriptors itself establishes ambiguity.
                self.inputs
                    .extend(paths.into_iter().filter(|path| path.is_file()));
                self.warnings
                    .push("Multiple .uproject files. Set targets.unreal explicitly.".into());
            }
            return;
        };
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
    project.unreal(root);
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
    use super::{godot_version, unity_version};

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
