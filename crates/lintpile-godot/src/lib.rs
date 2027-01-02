//! Godot 4 text scenes. Keep the graph separate from clone detection: expanding
//! a scoped script check must not enroll every other script as a clone input.
use std::collections::{BTreeMap, BTreeSet};

use camino::Utf8Path;
use lintpile_core::{
    Confidence, Diagnostic, FileContext, FileGap, Hint, Inventory, LineIndex, Linter,
    LintpileConfig, Location, RuleCategory, RuleMetadata, Severity, Span, WorkspaceAnalysis,
    WorkspaceContext, WorkspaceFileSummary,
};

const ID: &str = "godot/missing-signal-handler";

pub struct GodotLinter {
    active: bool,
}

impl GodotLinter {
    pub fn new(cfg: &LintpileConfig) -> Self {
        let active = cfg.effective_severity(ID, Severity::Warning).is_some()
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

    fn workspace_only(&self, _: &str) -> bool {
        true
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![RuleMetadata {
            id: ID.into(),
            linter: self.name().into(),
            name: "Missing Godot signal handler".into(),
            description:
                "A scene connection names an _on_ handler absent from its attached GDScript receiver."
                    .into(),
            default_severity: Severity::Warning,
            category: RuleCategory::Correctness,
            confidence: Confidence::Medium,
            fixable: false,
            tags: vec!["godot".into(), "gdscript".into(), "signals".into()],
            requires: BTreeMap::from([("godot".into(), ">=4, <5".into())]),
            maturity: lintpile_core::RuleMaturity::Unassessed,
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
        self.analyze_workspace(ctx, cfg).diagnostics
    }

    fn analyze_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> WorkspaceAnalysis {
        if !self.active {
            return WorkspaceAnalysis::default();
        }
        let files = ctx.manifest_files(cfg, self);
        // With no scenes there are no signal bindings to check.
        let mut scenes = files
            .keys()
            .filter(|p| p.extension() == Some("tscn"))
            .peekable();
        if scenes.peek().is_none() {
            return WorkspaceAnalysis::default();
        }
        // res:// is project-relative. Abstaining across roots is not a repair.
        if files
            .keys()
            .any(|p| p.file_name() == Some("project.godot") && p.as_str() != "project.godot")
        {
            return WorkspaceAnalysis {
                inventory: Inventory::Partial,
                ..WorkspaceAnalysis::default()
            };
        }
        let mut analysis = WorkspaceAnalysis::default();
        // Only ambiguity on a requested path affects this analysis.
        let mut lookup = |path: &Utf8Path| match files.file(path) {
            Ok(file) => Some(file),
            Err(FileGap::Duplicate) => {
                analysis.inventory = Inventory::Partial;
                None
            }
            Err(_) => None,
        };
        let read = |f: &WorkspaceFileSummary| ctx.read_text(f, cfg);
        if lookup(Utf8Path::new("project.godot"))
            .and_then(read)
            .is_none()
        {
            return analysis;
        }
        // Group requests, not script contents: only one receiver's names and UID
        // need to be resident, even when every scene uses a different script.
        let mut requests = BTreeMap::new();
        let mut order = 0;
        for path in scenes {
            let Some(file) = lookup(path) else { continue };
            let Some(scene) = read(file) else { continue };
            let Some(bindings) = parse(&scene) else {
                continue;
            };
            if bindings.is_empty() {
                continue;
            }
            let index = LineIndex::new(&scene);
            for binding in bindings {
                let Some(script) = lookup(Utf8Path::new(binding.path)) else {
                    continue;
                };
                requests
                    .entry(script.rel_path.as_path())
                    .or_insert_with(Vec::new)
                    .push(Request::new(order, binding, file, &scene, &index));
                order += 1;
            }
        }
        let mut out = Vec::new();
        for (path, mut bindings) in requests {
            let sidecar = bindings
                .iter()
                .any(|b| b.uid.is_some())
                .then(|| format!("{path}.uid"))
                .and_then(|uid| lookup(Utf8Path::new(&uid)));
            let actual = sidecar.and_then(read);
            let uid = actual.as_deref().map(str::trim);
            bindings.retain(|b| {
                b.uid
                    .as_deref()
                    .is_none_or(|expected| uid == Some(expected))
            });
            if bindings.is_empty() {
                continue;
            }
            let Some(code) = lookup(path).and_then(read) else {
                continue;
            };
            if !direct_script(&code) {
                continue;
            }
            let names: BTreeSet<_> = code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .filter(|word| word.starts_with("_on_"))
                .collect();
            for binding in bindings {
                report(
                    &mut out,
                    binding,
                    &names,
                    path,
                    sidecar.map(|f| f.rel_path.as_path()),
                );
            }
        }
        // Preserve scene and resource order, including multiple handlers per binding.
        out.sort_by_key(|(order, _)| *order);
        analysis.diagnostics = out.into_iter().map(|(_, diagnostic)| diagnostic).collect();
        analysis
    }
}

struct Request {
    order: usize,
    path: String,
    uid: Option<String>,
    handlers: Vec<PendingHandler>,
}

impl Request {
    fn new(
        order: usize,
        binding: Binding<'_>,
        file: &WorkspaceFileSummary,
        scene: &str,
        index: &LineIndex,
    ) -> Self {
        let handlers = binding
            .handlers
            .into_iter()
            .map(
                |Handler {
                     target,
                     method,
                     offset,
                 }| PendingHandler {
                    target: target.into(),
                    method: method.into(),
                    location: Location::file(file.rel_path.clone()).with_span(
                        Span::new(offset, offset + method.len()),
                        Some(index.line_col(scene, offset)),
                    ),
                },
            )
            .collect();
        Self {
            order,
            path: binding.path.into(),
            uid: binding.uid.map(str::to_owned),
            handlers,
        }
    }
}

struct PendingHandler {
    target: String,
    method: String,
    location: Location,
}

// rule-source: godot/missing-signal-handler lookup
fn report(
    out: &mut Vec<(usize, Diagnostic)>,
    binding: Request,
    names: &BTreeSet<&str>,
    script: &Utf8Path,
    sidecar: Option<&Utf8Path>,
) {
    for PendingHandler {
        target,
        method,
        location,
    } in binding.handlers
    {
        // Even an ambiguous mention (e.g. an annotation or multiline
        // declaration) is reason to abstain, not to infer absence.
        if names.contains(method.as_str()) {
            continue;
        }
        let receiver = if target == "." {
            "scene root".to_owned()
        } else {
            format!("node `{target}`")
        };
        let mut diagnostic = Diagnostic::new(
            ID,
            "godot",
            Severity::Warning,
            format!(
                "Signal handler `{method}` is absent from the {receiver} script `{}`",
                binding.path
            ),
            location,
        )
        .with_confidence(Confidence::Medium)
        .with_related(Location::file(script), "Receiver script")
        .with_hint(Hint::new(
            "Check for a renamed handler or stale connection in the scene editor.",
        ));
        if let Some(path) = binding.uid.as_ref().and(sidecar) {
            diagnostic = diagnostic.with_related(Location::file(path), "Receiver script UID");
        }
        out.push((binding.order, diagnostic));
    }
}

// Only ordinary engine bases without user-defined ancestors. Do not guess
// about extension classes, replacement scripts or dynamic method providers.
fn direct_script(code: &str) -> bool {
    // Only accept an optional standalone @tool, then an optional class_name.
    // Never scan past other declarations or into strings for an extends line.
    let mut lines = code
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| !line.is_empty())
        .peekable();
    lines.next_if_eq(&"@tool");
    let mut declaration = || {
        let mut words = lines.next()?.split_ascii_whitespace();
        let pair = (words.next()?, words.next()?);
        words.next().is_none().then_some(pair)
    };
    let base = match declaration() {
        Some(("class_name", name)) if lintpile_core::symbols::is_ascii_identifier(name, false) => {
            declaration()
        }
        first => first,
    };
    matches!(
        base,
        Some((
            "extends",
            "Node" | "Node2D" | "Node3D" | "Control" | "Panel"
        ))
    ) && !["set_script", "_get_method_list", "_has_method"]
        .iter()
        .any(|s| code.contains(s))
}

struct Binding<'a> {
    path: &'a str,
    uid: Option<&'a str>,
    handlers: Vec<Handler<'a>>,
}

struct Handler<'a> {
    target: &'a str,
    method: &'a str,
    offset: usize,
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

fn handler(line: &str, start: usize) -> Option<Handler<'_>> {
    // Narrow to the editor's simple connection form. Avoid mistaking a
    // quoted argument, path or UID for a receiver or method attribute.
    let source = line.strip_prefix("[connection signal=\"")?;
    let (signal, source) = source.split_once("\" from=\"")?;
    let (from, rest) = source.split_once("\" to=\"")?;
    let (target, method) = rest.split_once("\" method=\"")?;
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
    Some(Handler {
        target,
        method,
        offset: start + line.len() - method.len() - 2,
    })
}

fn parse(scene: &str) -> Option<Vec<Binding<'_>>> {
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
    // lintpile-ignore-next-line[project/physical-line-syntax]: Godot scene resource records, not script syntax.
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
        if let Some(connection) = handler(line, start) {
            handlers.push(connection);
        }
        nodes.consume(line)?;
    }
    if quoted || handlers.is_empty() {
        return None;
    }
    // Group by script so several receivers using one script only read it once.
    let mut grouped = BTreeMap::new();
    for connection in handlers {
        if let Some(Some(value)) = nodes.paths.get(connection.target)
            && let Some(id) = value
                .strip_prefix("ExtResource(\"")
                .and_then(|s| s.strip_suffix("\")"))
        {
            grouped.entry(id).or_insert_with(Vec::new).push(connection);
        }
    }
    Some(
        grouped
            .into_iter()
            .filter_map(|(id, handlers)| binding(nodes.scripts.get(id)?, handlers))
            .collect(),
    )
}

fn binding<'a>(resource: &'a str, handlers: Vec<Handler<'a>>) -> Option<Binding<'a>> {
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
    // Only paths reached through a chain of ordinary, locally declared nodes.
    paths: BTreeMap<String, Option<&'a str>>,
    current: Option<String>,
}

impl<'a> Nodes<'a> {
    fn consume(&mut self, line: &'a str) -> Option<()> {
        if line.starts_with('[') {
            self.current = None;
        }
        if line.starts_with("[ext_resource type=\"Script\" ") {
            let id = field(line, " id=\"")?;
            if self.scripts.insert(id, line).is_some() {
                return None;
            }
        } else if line.starts_with("[node ") {
            self.node(line)?;
        } else if let Some(value) = line.strip_prefix("script = ")
            && let Some(path) = &self.current
        {
            let slot = self.paths.get_mut(path)?;
            if slot.is_some() {
                return None;
            }
            // Retain an unsupported attachment as an occupied slot, not
            // an invitation to infer a script from a second assignment.
            *slot = Some(value);
        }
        Some(())
    }

    fn node(&mut self, line: &str) -> Option<()> {
        let plain = !line.contains(" instance=") && field(line, " type=\"").is_some();
        let path = if self.paths.is_empty() {
            if !plain || line.contains(" parent=") {
                return None;
            }
            ".".to_owned()
        } else {
            let parent = field(line, " parent=\"")?;
            if !plain || !self.paths.contains_key(parent) {
                return Some(());
            }
            let name = field(line, " name=\"")?;
            if name.is_empty() || name.contains(['/', ':', '%', '.', '@']) {
                return Some(());
            }
            if parent == "." {
                name.to_owned()
            } else {
                format!("{parent}/{name}")
            }
        };
        if self.paths.insert(path.clone(), None).is_some() {
            return None;
        }
        self.current = Some(path);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_test_support::workspace;

    const DOCK: &str = r#"[gd_scene format=3]
[ext_resource type="Script" uid="uid://abc" path="res://dock.gd" id="1"]
[node name="Dock" type="Panel"]
script = ExtResource("1")
[node name="Apply" type="Button" parent="."]
[node name="Save" type="Button" parent="."]
[connection signal="pressed" from="Apply" to="." method="_on_apply_pressed"]
[connection signal="pressed" from="Save" to="." method="_on_save_pressed"]
"#;

    #[test]
    fn nested_project_only_limits_active_scene_analysis() {
        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("godot".into(), "4.4".into());
        let projects = [("project.godot", vec![]), ("Demo/project.godot", vec![])];
        let active = GodotLinter::new(&cfg);
        let empty = workspace(projects.clone());
        assert_eq!(
            active.analyze_workspace(&empty, &cfg).inventory,
            Inventory::Complete
        );
        let scenes = workspace(
            projects
                .into_iter()
                .chain([("dock.tscn", DOCK.as_bytes().to_vec())]),
        );
        assert_eq!(
            active.analyze_workspace(&scenes, &cfg).inventory,
            Inventory::Partial
        );
        cfg.rules
            .insert(ID.into(), lintpile_core::RuleSeverityOverride::Off);
        let disabled = GodotLinter::new(&cfg);
        assert_eq!(
            disabled.analyze_workspace(&scenes, &cfg).inventory,
            Inventory::Complete
        );
    }

    #[test]
    fn duplicate_summary_only_blocks_bindings_that_need_it() {
        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("godot".into(), "4.4".into());
        let linter = GodotLinter::new(&cfg);
        let plain = DOCK.replace(r#" uid="uid://abc""#, "");
        let script = b"extends Panel\n# _on_save_pressed\n";
        let mut ctx = workspace([
            ("project.godot", vec![]),
            ("a.tscn", DOCK.as_bytes().to_vec()),
            ("b.tscn", plain.as_bytes().to_vec()),
            ("c.tscn", plain.replace("dock.gd", "alt.gd").into_bytes()),
            ("dock.gd", script.to_vec()),
            ("dock.gd.uid", b"uid://abc".to_vec()),
            ("alt.gd", script.to_vec()),
            ("alt.gd.uid", vec![]),
        ]);
        for (path, expected, inventory) in [
            ("project.godot", vec![], Inventory::Partial),
            ("a.tscn", vec!["b.tscn", "c.tscn"], Inventory::Partial),
            ("dock.gd", vec!["c.tscn"], Inventory::Partial),
            ("dock.gd.uid", vec!["b.tscn", "c.tscn"], Inventory::Partial),
            (
                "alt.gd.uid",
                vec!["a.tscn", "b.tscn", "c.tscn"],
                Inventory::Complete,
            ),
        ] {
            lintpile_test_support::with_duplicate_summaries(&mut ctx, path, |ctx| {
                let result = linter.analyze_workspace(ctx, &cfg);
                assert_eq!(result.inventory, inventory, "{path}");
                let scenes: Vec<_> = result
                    .diagnostics
                    .iter()
                    .map(|d| d.location.path.as_str())
                    .collect();
                assert_eq!(scenes, expected, "{path}");
            });
        }
    }

    #[test]
    fn shared_receiver_reads_once_but_compares_each_scene_uid() {
        use anyhow::Result;
        use camino::Utf8PathBuf;
        use lintpile_core::{FileMetadata, ReadOnlyFs};
        use std::sync::{Arc, Mutex};

        struct Probe {
            fs: Arc<dyn ReadOnlyFs>,
            reads: Mutex<BTreeMap<Utf8PathBuf, usize>>,
        }
        impl ReadOnlyFs for Probe {
            fn exists(&self, path: &Utf8Path) -> bool {
                self.fs.exists(path)
            }
            fn metadata(&self, path: &Utf8Path) -> Result<FileMetadata> {
                self.fs.metadata(path)
            }
            fn read_dir(&self, path: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
                self.fs.read_dir(path)
            }
            fn read_bytes(&self, _: &Utf8Path) -> Result<Vec<u8>> {
                panic!("expected bounded workspace reads")
            }
            fn read_prefix(&self, path: &Utf8Path, limit: usize) -> Result<Vec<u8>> {
                *self.reads.lock().unwrap().entry(path.into()).or_default() += 1;
                self.fs.read_prefix(path, limit)
            }
        }

        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("godot".into(), "4.4".into());
        let linter = GodotLinter::new(&cfg);
        let script = b"extends Panel\n# _on_save_pressed\n".as_slice();
        for (uid, code, expected_reads, expected_scenes) in [
            ("abc", script, 1, &["a.tscn", "c.tscn"][..]),
            ("xyz", script, 1, &["b.tscn"][..]),
            ("other", script, 0, &[][..]),
            ("abc", b"extends Panel\n# \x81", 1, &[][..]),
            ("abc", b"extends CustomBase", 1, &[][..]),
        ] {
            let mut ctx = workspace([
                ("project.godot", b"config_version=5\n".to_vec()),
                ("a.tscn", DOCK.as_bytes().to_vec()),
                (
                    "b.tscn",
                    DOCK.replace("uid://abc", "uid://xyz").into_bytes(),
                ),
                ("c.tscn", DOCK.as_bytes().to_vec()),
                ("dock.gd", code.to_vec()),
                ("dock.gd.uid", format!("uid://{uid}\n").into_bytes()),
            ]);
            let probe = Arc::new(Probe {
                fs: ctx.fs,
                reads: Mutex::default(),
            });
            ctx.fs = probe.clone();
            let hits = linter.check_workspace(&ctx, &cfg);
            let scenes: Vec<_> = hits.iter().map(|d| d.location.path.as_str()).collect();
            assert_eq!(scenes, expected_scenes);
            let reads = probe.reads.lock().unwrap();
            assert_eq!(
                reads
                    .get(Utf8Path::new("dock.gd"))
                    .copied()
                    .unwrap_or_default(),
                expected_reads
            );
            assert_eq!(reads[Utf8Path::new("dock.gd.uid")], 1);
        }
    }

    #[test]
    fn receiver_order_does_not_change_scene_order_or_attach_an_unused_uid() {
        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("godot".into(), "4.4".into());
        let script = b"extends Panel\n# _on_save_pressed\n";
        let ctx = workspace([
            ("project.godot", b"config_version=5\n".to_vec()),
            (
                "a.tscn",
                DOCK.replace(r#" uid="uid://abc""#, "").into_bytes(),
            ),
            ("b.tscn", DOCK.replace("dock.gd", "alt.gd").into_bytes()),
            ("c.tscn", DOCK.as_bytes().to_vec()),
            ("dock.gd", script.to_vec()),
            ("dock.gd.uid", b"uid://abc\n".to_vec()),
            ("alt.gd", script.to_vec()),
            ("alt.gd.uid", b"uid://abc\n".to_vec()),
        ]);
        let hits = GodotLinter::new(&cfg).check_workspace(&ctx, &cfg);
        let sites: Vec<_> = hits
            .iter()
            .map(|d| (d.location.path.as_str(), d.related.len()))
            .collect();
        assert_eq!(sites, [("a.tscn", 1), ("b.tscn", 2), ("c.tscn", 2)]);
    }

    fn dock_findings(header: &str, apply: &str, uid: Option<&str>) -> Vec<Diagnostic> {
        let mut cfg = LintpileConfig::default();
        cfg.targets.insert("godot".into(), "4.4".into());
        let script =
            format!("{header}\nfunc {apply}():\n    pass\nfunc _on_save_pressed():\n    pass\n");
        let mut files = vec![
            ("project.godot", b"config_version=5\n".to_vec()),
            ("dock.tscn", DOCK.as_bytes().to_vec()),
            ("dock.gd", script.into_bytes()),
        ];
        if let Some(uid) = uid {
            files.push(("dock.gd.uid", uid.as_bytes().to_vec()));
        }
        GodotLinter::new(&cfg).check_workspace(&workspace(files), &cfg)
    }

    #[test]
    fn editor_dock_reports_only_the_renamed_callback() {
        let uid = Some("uid://abc\n");
        let start = DOCK.find("_on_apply_pressed").unwrap();
        for header in [
            "extends Control",
            "extends Panel",
            "@tool\nextends Control",
            "@tool\nextends Panel",
            "# editor\r\n@tool # dock\r\n\r\nclass_name MaterialDock\r\nextends Panel",
        ] {
            let hits = dock_findings(header, "_on_apply_renamed", uid);
            assert_eq!(hits.len(), 1, "{header}");
            let hit = &hits[0];
            assert_eq!(hit.rule_id, ID);
            assert_eq!(
                hit.location.span,
                Some(Span::new(start, start + "_on_apply_pressed".len()))
            );
            assert!(hit.fix.is_none());
            assert_eq!(
                dock_findings(header, "_on_apply_pressed", uid),
                Vec::<Diagnostic>::new(),
                "{header}"
            );
        }
    }

    #[test]
    fn editor_dock_requires_a_known_base_and_script_identity() {
        for header in [
            "@tool()\nextends Panel",
            "@tool extra\nextends Panel",
            "@tool\n@tool\nextends Panel",
            "@tool\nextends UserPanel",
            "@tool\nconst TEXT = \"\"\"\nextends Panel\n\"\"\"",
            "@tool\nextends Panel\nfunc _ready():\n    set_script(null)",
        ] {
            assert!(
                dock_findings(header, "_on_apply_renamed", Some("uid://abc")).is_empty(),
                "{header}"
            );
        }
        for uid in [None, Some("uid://other")] {
            assert_eq!(
                dock_findings("@tool\nextends Panel", "_on_apply_renamed", uid),
                Vec::<Diagnostic>::new(),
                "{uid:?}"
            );
        }
    }
}
