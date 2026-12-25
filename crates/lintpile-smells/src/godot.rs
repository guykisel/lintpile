//! Godot 4 text scenes. Keep the graph separate from clone detection: expanding
//! a scoped script check must not enroll every other script as a clone input.
use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, LineIndex, Linter, LintpileConfig, Location,
    RuleCategory, RuleMetadata, Severity, Span, WorkspaceContext, WorkspaceFileSummary,
};

const ID: &str = "godot/missing-signal-handler";

pub struct GodotLinter {
    active: bool,
}

impl GodotLinter {
    pub fn new(cfg: &LintpileConfig) -> Self {
        let active = cfg.linters.yaml.enabled
            && cfg.effective_severity(ID, Severity::Warning).is_some()
            && cfg.targets.iter().any(|(key, version)| {
                key.eq_ignore_ascii_case("godot")
                    && version.trim().trim_start_matches('v').split('.').next() == Some("4")
            });
        Self { active }
    }
}

impl Linter for GodotLinter {
    fn name(&self) -> &'static str {
        "godot"
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![RuleMetadata {
            id: ID.into(),
            linter: self.name().into(),
            name: "Missing Godot signal handler".into(),
            description:
                "A scene connection names an _on_ handler absent from its root GDScript receiver."
                    .into(),
            default_severity: Severity::Warning,
            category: RuleCategory::Correctness,
            confidence: Confidence::Medium,
            fixable: false,
            tags: vec!["godot".into(), "gdscript".into(), "signals".into()],
            requires: BTreeMap::from([("godot".into(), ">=4, <5".into())]),
            docs_url: None,
        }]
    }

    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        self.active
            && (matches!(path.extension(), Some("tscn" | "gd"))
                || path.as_str().ends_with(".gd.uid")
                || path.file_name() == Some("project.godot"))
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        self.is_workspace_manifest(path)
    }

    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        if !self.active {
            return Vec::new();
        }
        let files: BTreeMap<_, _> = ctx
            .files
            .iter()
            .filter(|f| self.is_workspace_manifest(&f.rel_path))
            .map(|f| (f.rel_path.as_path(), f))
            .collect();
        // res:// is project-relative, never relative to a nested demo or add-on.
        if files
            .keys()
            .any(|p| p.file_name() == Some("project.godot") && p.as_str() != "project.godot")
        {
            return Vec::new();
        }
        let read = |f: &WorkspaceFileSummary| {
            if f.is_binary
                || f.metadata.is_symlink
                || f.metadata.size > cfg.workspace.max_text_read_bytes
            {
                return None;
            }
            let bytes = ctx
                .fs
                .read_prefix(&f.rel_path, f.size.checked_add(1)?)
                .ok()?;
            if bytes.contains(&0) || bytes.len() != f.size {
                return None;
            }
            String::from_utf8(bytes).ok()
        };
        if files
            .get(Utf8Path::new("project.godot"))
            .and_then(|f| read(f))
            .is_none()
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        for file in files
            .values()
            .filter(|f| f.rel_path.extension() == Some("tscn"))
        {
            let Some(scene) = read(file) else { continue };
            let Some(binding) = parse(&scene) else {
                continue;
            };
            let Some(script) = files.get(Utf8Path::new(binding.path)) else {
                continue;
            };
            let sidecar = if let Some(uid) = binding.uid {
                let sidecar = format!("{}.uid", binding.path);
                let Some(file) = files.get(Utf8Path::new(&sidecar)) else {
                    continue;
                };
                if read(file).as_deref().map(str::trim) != Some(uid) {
                    continue;
                }
                Some(file.rel_path.as_path())
            } else {
                None
            };
            let Some(code) = read(script) else { continue };
            if !direct_script(&code) {
                continue;
            }
            report(&mut out, &scene, file, binding, &code, script, sidecar);
        }
        out
    }
}

fn report(
    out: &mut Vec<Diagnostic>,
    scene: &str,
    file: &WorkspaceFileSummary,
    binding: Binding<'_>,
    code: &str,
    script: &WorkspaceFileSummary,
    sidecar: Option<&Utf8Path>,
) {
    let names: BTreeSet<_> = code
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| word.starts_with("_on_"))
        .collect();
    let index = LineIndex::new(scene);
    for (method, offset) in binding.handlers {
        // Even an ambiguous mention (e.g. an annotation or multiline
        // declaration) is reason to abstain, not to infer absence.
        if names.contains(method) {
            continue;
        }
        let loc = Location::file(file.rel_path.clone()).with_span(
            Span::new(offset, offset + method.len()),
            Some(index.line_col(scene, offset)),
        );
        let mut diagnostic = Diagnostic::new(
            ID,
            "godot",
            Severity::Warning,
            format!(
                "Signal handler `{method}` is absent from the scene root script `{}`",
                binding.path
            ),
            loc,
        )
        .with_confidence(Confidence::Medium)
        .with_related(Location::file(script.rel_path.clone()), "Receiver script")
        .with_hint(Hint::new(
            "Check for a renamed handler or stale connection in the scene editor.",
        ));
        if let Some(path) = sidecar {
            diagnostic = diagnostic.with_related(Location::file(path), "Receiver script UID");
        }
        out.push(diagnostic);
    }
}

// Only ordinary engine bases without user-defined ancestors. Do not guess
// about extension classes, replacement scripts or dynamic method providers.
fn direct_script(code: &str) -> bool {
    let first = code
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    matches!(
        first,
        Some("extends Node" | "extends Node2D" | "extends Node3D" | "extends Control")
    ) && !["set_script", "_get_method_list", "_has_method"]
        .iter()
        .any(|s| code.contains(s))
}

struct Binding<'a> {
    path: &'a str,
    uid: Option<&'a str>,
    handlers: Vec<(&'a str, usize)>,
}

// Recognize only plain quoted attributes on editor-written, single-line tags.
fn field<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(key)?;
    let (value, _) = rest.split_once('"')?;
    (!value.contains('\\')).then_some(value)
}

// Keep physical offsets while ignoring headers embedded in quoted property values.
fn inside_string(line: &str, mut quoted: bool) -> bool {
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            ';' if !quoted => break,
            _ => {}
        }
    }
    quoted
}

fn root_handler(line: &str) -> Option<(&str, usize)> {
    // Narrow to the editor's simple connection form. Avoid mistaking a
    // quoted argument, path or UID for a receiver or method attribute.
    let source = line.strip_prefix("[connection signal=\"")?;
    let (signal, source) = source.split_once("\" from=\"")?;
    let (from, method) = source.split_once("\" to=\".\" method=\"")?;
    let method = method.strip_suffix("\"]")?;
    if signal.is_empty()
        || from.is_empty()
        || signal.contains('"')
        || from.contains('"')
        || !method.starts_with("_on_")
        || !method
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some((method, line.len() - method.len() - 2))
}

fn parse(scene: &str) -> Option<Binding<'_>> {
    let header = scene.lines().next()?;
    if !header.starts_with("[gd_scene ")
        || !header
            .trim_end_matches(']')
            .split_whitespace()
            .any(|s| s == "format=3")
    {
        return None;
    }
    let mut nodes = Nodes::default();
    let mut handlers = Vec::new();
    let mut offset = 0;
    let mut quoted = false;
    for raw in scene.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = raw.trim_end();
        // Multiline text properties can contain entire fake section headers.
        let inside = quoted;
        quoted = inside_string(line, quoted);
        if inside || quoted {
            continue;
        }
        if let Some((method, column)) = root_handler(line) {
            handlers.push((method, start + column));
        }
        nodes.consume(line)?;
    }
    if quoted || handlers.is_empty() {
        return None;
    }
    let resource = *nodes.scripts.get(nodes.receiver?)?;
    let path = field(resource, " path=\"")?.strip_prefix("res://")?;
    if Utf8Path::new(path).extension() != Some("gd")
        || path.contains(':')
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return None;
    }
    Some(Binding {
        path,
        uid: field(resource, " uid=\""),
        handlers,
    })
}

#[derive(Default)]
struct Nodes<'a> {
    scripts: BTreeMap<&'a str, &'a str>,
    root_seen: bool,
    root: bool,
    receiver: Option<&'a str>,
}

impl<'a> Nodes<'a> {
    fn consume(&mut self, line: &'a str) -> Option<()> {
        if line.starts_with('[') {
            self.root = false;
        }
        if line.starts_with("[ext_resource type=\"Script\" ") {
            let id = field(line, " id=\"")?;
            if self.scripts.insert(id, line).is_some() {
                return None;
            }
        } else if line.starts_with("[node ") && !self.root_seen {
            if line.contains(" instance=")
                || line.contains(" parent=")
                || !line.contains(" type=\"")
            {
                return None;
            }
            self.root_seen = true;
            self.root = true;
        } else if self.root && line.starts_with("script = ") {
            let id = line
                .strip_prefix("script = ExtResource(\"")?
                .strip_suffix("\")")?;
            if self.receiver.replace(id).is_some() {
                return None;
            }
        }
        Some(())
    }
}
