//! Immutable proposed inputs. A local path listing alone cannot construct this type.
mod attributes;
mod batch;
mod input;
mod paths;

use paths::{PathMap, SubmissionPath};

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{GraphInput, PathFilter};
type ContextInput<'a> = dyn Fn(&Utf8Path) -> Option<GraphInput> + 'a;

// Replacement refs can substitute both the base tree and blob bytes, even
// when cat-file --batch echoes the requested object ID in its header.
pub(super) fn staged_git(root: &Utf8Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(root)
        .arg("--no-replace-objects")
        .env("GIT_NO_LAZY_FETCH", "1");
    git
}

pub(super) fn git_output(root: &Utf8Path, args: &[&str]) -> Result<String> {
    super::run_vcs_output(&mut staged_git(root), args)
}

/// What a provider can supply for a staged check, independent of its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedSource {
    Unsupported,
    LocalPaths,
    Exact,
}

/// A complete offline inventory. Omission means absence, never an unreadable file.
pub type Manifest = BTreeMap<Utf8PathBuf, Vec<u8>>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Blob {
    Git { mode: String, oid: String },
    Bytes(Vec<u8>),
}

impl Blob {
    fn is_symlink_with_oid(&self, expected: &str) -> bool {
        let Self::Git { mode, oid } = self else {
            return false;
        };
        mode == "120000" && oid == expected
    }

    fn read(&self, root: &Utf8Path) -> Result<Vec<u8>> {
        match self {
            Self::Bytes(bytes) => Ok(bytes.clone()),
            Self::Git { mode, oid } => {
                ensure!(
                    matches!(mode.as_str(), "100644" | "100755"),
                    "unsupported staged file mode {mode}"
                );
                let output = staged_git(root)
                    .args(["cat-file", "blob", oid])
                    .output()
                    .context("run git cat-file for staged input")?;
                ensure!(output.status.success(), "could not read staged blob {oid}");
                Ok(output.stdout)
            }
        }
    }
}

/// Paths are relative to the provider root. Moves are a deletion and an addition,
/// so even ambiguous renames preserve both spellings without guessing lineage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

type Inventory = PathMap<Blob>;

#[derive(Debug)]
pub struct Submission {
    root: Utf8PathBuf,
    pub base_id: String,
    pub proposed_id: String,
    changes: PathMap<Change>,
    files: Inventory,
    base_attributes: Inventory,
    replaced_symlinks: BTreeSet<Utf8PathBuf>,
}

pub(super) fn validate(path: &Utf8Path) -> Result<()> {
    ensure!(
        !path.as_str().is_empty()
            && path
                .as_std_path()
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
        "invalid submission path {path}"
    );
    Ok(())
}

fn identity(files: &Inventory) -> String {
    let mut hash = blake3::Hasher::new();
    for (path, blob) in files.iter() {
        hash.update(path.as_str().as_bytes()).update(&[0]);
        match blob {
            Blob::Git { mode, oid } => hash
                .update(mode.as_bytes())
                .update(&[0])
                .update(oid.as_bytes()),
            Blob::Bytes(bytes) => hash.update(blake3::hash(bytes).as_bytes()),
        };
        hash.update(&[0]);
    }
    hash.finalize().to_hex().to_string()
}

impl Submission {
    /// Compare two complete inventories supplied by a trusted exporter.
    pub fn from_manifests(root: &Utf8Path, base: Manifest, proposed: Manifest) -> Result<Self> {
        let mut changes = PathMap::new();
        let mut previous = Inventory::new();
        for (path, bytes) in base {
            let path = SubmissionPath::try_from(path)?;
            if !proposed.contains_key(path.path()) {
                changes.insert(path.clone(), Change::Deleted);
            }
            previous.insert(path, Blob::Bytes(bytes));
        }
        let base_id = identity(&previous);
        let mut files = Inventory::new();
        for (path, bytes) in proposed {
            let path = SubmissionPath::try_from(path)?;
            let blob = Blob::Bytes(bytes);
            match previous.get(path.path()) {
                Some(old) if old == &blob => (),
                Some(_) => changes.insert(path.clone(), Change::Modified),
                None => changes.insert(path.clone(), Change::Added),
            }
            files.insert(path, blob);
        }
        Ok(Self {
            root: root.to_owned(),
            base_id,
            proposed_id: identity(&files),
            changes,
            files,
            base_attributes: Inventory::new(),
            replaced_symlinks: BTreeSet::new(),
        })
    }

    pub fn changes(&self) -> &BTreeMap<Utf8PathBuf, Change> {
        &self.changes
    }

    /// Discover policy from the proposed inventory even when the checkout lacks it.
    pub fn config(&self, cwd: &Utf8Path) -> Result<(lintpile_core::LintpileConfig, Utf8PathBuf)> {
        use lintpile_core::LintpileConfig;
        let start = cwd.strip_prefix(&self.root)?;
        for dir in start.ancestors() {
            let candidate = dir.join(LintpileConfig::FILE_NAME);
            if self.files.contains_key(&candidate) {
                let cfg = LintpileConfig::load_from(&candidate, |path| {
                    let mut rel = Utf8PathBuf::new();
                    for part in path.components() {
                        match part {
                            camino::Utf8Component::Normal(name) => rel.push(name),
                            camino::Utf8Component::CurDir => (),
                            camino::Utf8Component::ParentDir if rel.pop() => (),
                            camino::Utf8Component::Prefix(_)
                            | camino::Utf8Component::RootDir
                            | camino::Utf8Component::ParentDir => {
                                anyhow::bail!("configuration outside submission: {path}")
                            }
                        }
                    }
                    let bytes = self
                        .read(&rel)?
                        .with_context(|| format!("missing proposed configuration {rel}"))?;
                    Ok((rel, String::from_utf8(bytes)?))
                })?;
                return Ok((cfg, self.root.join(dir)));
            }
        }
        Ok((LintpileConfig::default(), cwd.to_owned()))
    }

    pub fn inventory(&self) -> impl Iterator<Item = &Utf8Path> {
        self.files.keys().map(Utf8PathBuf::as_path)
    }

    pub fn contains(&self, path: &Utf8Path) -> bool {
        self.files.contains_key(path)
    }

    /// Absent paths return None. An unavailable object is an error.
    pub fn read(&self, path: &Utf8Path) -> Result<Option<Vec<u8>>> {
        self.files
            .get(path)
            .map(|blob| blob.read(&self.root))
            .transpose()
    }

    pub(super) fn git(root: &Utf8Path) -> Result<Self> {
        // Pin the base before reading the diff. Never run write-tree or refresh the index.
        let head = staged_git(root)
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()
            .context("run git rev-parse for staged base")?;
        let mut files = Inventory::new();
        let mut base_attributes = Inventory::new();
        let mut args = vec![
            "diff",
            "--cached",
            // A diff display preference must not hide staged gitlink changes.
            "--ignore-submodules=none",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "-z",
        ];
        let revision = std::str::from_utf8(&head.stdout)?.trim();
        if head.status.success() {
            args.push(revision);
            let tree = git_output(root, &["ls-tree", "-r", "-z", revision])?;
            for record in tree.split_terminator('\0') {
                let (header, path) = record.split_once('\t').context("missing base path")?;
                let mut fields = header.split_whitespace();
                let mode = fields.next().context("missing base mode")?.to_owned();
                let oid = fields.nth(1).context("missing base object")?.to_owned();
                let path = SubmissionPath::try_from(Utf8PathBuf::from(path))?;
                let blob = Blob::Git { mode, oid };
                if path.path().file_name() == Some(".gitattributes") {
                    base_attributes.insert(path.clone(), blob.clone());
                }
                files.insert(path, blob);
            }
        } else {
            ensure!(head.status.code() == Some(1), "cannot resolve Git HEAD");
            git_output(root, &["symbolic-ref", "HEAD"])?;
        }
        let base_id = identity(&files);
        args.push("--");
        let raw = git_output(root, &args)?;
        let mut records = raw.split_terminator('\0');
        let mut changes = PathMap::new();
        let mut replaced_symlinks = BTreeSet::new();
        while let Some(header) = records.next() {
            let path = Utf8PathBuf::from(records.next().context("missing staged path")?);
            let path = SubmissionPath::try_from(path)?;
            let mut fields = header.split_whitespace();
            let mode = fields.nth(1).context("missing staged mode")?.to_owned();
            let oid = fields.nth(1).context("missing staged object")?.to_owned();
            let change = match fields.next() {
                Some("D") => Change::Deleted,
                Some("A") => Change::Added,
                Some("M" | "T") => Change::Modified,
                _ => anyhow::bail!("unmerged or unsupported staged path {}", path.path()),
            };
            if change == Change::Deleted {
                files.remove(&path);
            } else {
                // A Git symlink blob holds the target name, not the target contents.
                // Compare the same path in the pinned base before replacing it.
                if matches!(mode.as_str(), "100644" | "100755")
                    && files
                        .get(path.path())
                        .is_some_and(|old| old.is_symlink_with_oid(&oid))
                {
                    replaced_symlinks.insert(path.path().to_owned());
                }
                files.insert(path.clone(), Blob::Git { mode, oid });
            }
            changes.insert(path, change);
        }
        Ok(Self {
            root: root.to_owned(),
            base_id,
            proposed_id: identity(&files),
            changes,
            files,
            base_attributes,
            replaced_symlinks,
        })
    }

    /// Bind staged checks to the submission and selection that produced their files.
    pub fn prepare_graphs<'a>(
        &'a self,
        project: &'a Utf8Path,
        filter: &'a PathFilter,
        graphs: impl IntoIterator<Item = impl Fn(&Utf8Path) -> bool>,
    ) -> Result<PreparedSnapshot<'a>> {
        self.prepare_graph_inputs(
            project,
            filter,
            graphs.into_iter().map(|matches| {
                move |path: &Utf8Path| matches(path).then_some(GraphInput::Complete)
            }),
        )
    }

    /// Like `prepare_graphs`, with explicit byte requirements for companions.
    pub fn prepare_graph_inputs<'a>(
        &'a self,
        project: &'a Utf8Path,
        filter: &'a PathFilter,
        graphs: impl IntoIterator<Item = impl Fn(&Utf8Path) -> Option<GraphInput>>,
    ) -> Result<PreparedSnapshot<'a>> {
        self.prepare_with_context(project, filter, graphs, None)
    }

    /// Additional bounded inputs needed whenever there are non-deleted
    /// targets. As with graph companions these never trigger file checks.
    pub fn prepare_with_context<'a>(
        &'a self,
        project: &'a Utf8Path,
        filter: &'a PathFilter,
        graphs: impl IntoIterator<Item = impl Fn(&Utf8Path) -> Option<GraphInput>>,
        context: Option<&ContextInput<'_>>,
    ) -> Result<PreparedSnapshot<'a>> {
        Ok(PreparedSnapshot {
            submission: self,
            project,
            filter,
            view: self.materialize_inputs(project, filter, graphs, context)?,
        })
    }

    pub fn materialize(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        is_manifest: impl Fn(&Utf8Path) -> bool,
    ) -> Result<Snapshot> {
        self.materialize_graphs(project, filter, [is_manifest])
    }

    /// Each predicate describes one independent graph. Only selected changes
    /// (including deletions) trigger expansion, never copied companions.
    pub fn materialize_graphs(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        graphs: impl IntoIterator<Item = impl Fn(&Utf8Path) -> bool>,
    ) -> Result<Snapshot> {
        Ok(self
            .prepare_graphs(project, filter, graphs)?
            .into_snapshot())
    }

    /// Original project-relative keys, including deletions, before any graph expands.
    pub fn selected_paths<'a>(
        &'a self,
        project: &'a Utf8Path,
        filter: &'a PathFilter,
    ) -> Result<impl Iterator<Item = &'a Utf8Path>> {
        let prefix = self.project_prefix(project)?;
        Ok(self.selected_changes(prefix, filter).map(|(_, rel, _)| rel))
    }

    fn selected_changes<'a>(
        &'a self,
        prefix: &'a Utf8Path,
        filter: &'a PathFilter,
    ) -> impl Iterator<Item = (&'a Utf8Path, &'a Utf8Path, Change)> {
        self.changes.iter().filter_map(move |(path, change)| {
            let rel = path.strip_prefix(prefix).ok()?;
            filter
                .matches(rel)
                .then_some((path.as_path(), rel, *change))
        })
    }

    fn project_prefix<'a>(&self, project: &'a Utf8Path) -> Result<&'a Utf8Path> {
        project
            .strip_prefix(&self.root)
            .context("project outside submission")
    }

    fn materialize_inputs(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        graphs: impl IntoIterator<Item = impl Fn(&Utf8Path) -> Option<GraphInput>>,
        context: Option<&ContextInput<'_>>,
    ) -> Result<Snapshot> {
        let prefix = self.project_prefix(project)?;
        let mut paths = Vec::new();
        let mut deleted = Vec::new();
        let mut replaced_symlinks = Vec::new();
        for (path, rel, change) in self.selected_changes(prefix, filter) {
            if change == Change::Deleted {
                deleted.push(rel.to_owned());
            } else {
                if self.replaced_symlinks.contains(path) {
                    replaced_symlinks.push(rel.to_owned());
                }
                paths.push(rel.to_owned());
            }
        }
        let mut copy: BTreeMap<_, _> = paths
            .iter()
            .map(|p| (p.as_path(), GraphInput::Complete))
            .collect();
        let active: Vec<_> = graphs
            .into_iter()
            .filter(|matches| {
                paths
                    .iter()
                    .chain(&deleted)
                    .any(|p| matches(p).is_some_and(GraphInput::activates))
            })
            .collect();
        let context = context.filter(|_| !paths.is_empty());
        if !active.is_empty() || context.is_some() {
            for path in self.inventory().filter_map(|p| p.strip_prefix(prefix).ok()) {
                if let Some(input) = active
                    .iter()
                    .filter_map(|request| request(path))
                    .chain(context.and_then(|input| input(path)))
                    .max()
                    && filter.matches(path)
                {
                    copy.entry(path).or_insert(input);
                }
            }
        }
        let mut view = self
            .extract_inputs(project, copy.iter().map(|(&path, &input)| (path, input)))
            .context("materialize staged files")?;
        // Keep graph-only inputs separate: they must not expand file checks.
        for path in &paths {
            copy.remove(path.as_path());
        }
        view.companions = copy.into_keys().map(Utf8Path::to_owned).collect();
        view.paths = paths;
        view.deleted = deleted;
        view.replaced_symlinks = replaced_symlinks;
        Ok(view)
    }

    /// Copy selected policy inputs without exposing working-tree content.
    pub fn extract<'a>(
        &self,
        project: &Utf8Path,
        paths: impl IntoIterator<Item = &'a Utf8Path>,
    ) -> Result<Snapshot> {
        self.extract_inputs(
            project,
            paths.into_iter().map(|path| (path, GraphInput::Complete)),
        )
    }

    fn extract_inputs<'a>(
        &self,
        project: &Utf8Path,
        paths: impl IntoIterator<Item = (&'a Utf8Path, GraphInput)>,
    ) -> Result<Snapshot> {
        let prefix = project.strip_prefix(&self.root)?;
        let dir = tempfile::tempdir().context("create snapshot directory")?;
        let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
        let mut requests = Vec::new();
        for (path, input) in paths {
            validate(path)?;
            let blob = self
                .files
                .get(&prefix.join(path))
                .context("missing submission entry")?;
            let dest = root.join(path);
            std::fs::create_dir_all(dest.parent().context("missing snapshot parent")?)
                .context("create snapshot parent directories")?;
            match blob {
                Blob::Git { mode, oid } => {
                    requests.push((oid.as_str(), (path, mode.as_str(), input)));
                }
                Blob::Bytes(bytes) => {
                    use std::io::Write;
                    let bytes = match input {
                        GraphInput::Complete | GraphInput::Companion => bytes.as_slice(),
                        GraphInput::Prefix(cap) => &bytes[..cap.min(bytes.len())],
                    };
                    std::fs::File::create_new(dest)?.write_all(bytes)?;
                }
            }
        }
        batch::copy(&self.root, &root, requests)?;
        Ok(Snapshot {
            _dir: Arc::new(dir),
            root,
            paths: Vec::new(),
            deleted: Vec::new(),
            companions: Vec::new(),
            replaced_symlinks: Vec::new(),
        })
    }
}

/// Keeps the isolated analysis directory alive through report rendering.
#[derive(Debug, Clone)]
pub struct Snapshot {
    _dir: Arc<tempfile::TempDir>,
    pub root: Utf8PathBuf,
    companions: Vec<Utf8PathBuf>,
    pub paths: Vec<Utf8PathBuf>,
    pub deleted: Vec<Utf8PathBuf>,
    /// Selected regular files whose blobs were symlinks at the same path in HEAD.
    pub replaced_symlinks: Vec<Utf8PathBuf>,
}

impl Snapshot {
    /// Project-relative graph inputs already selected and copied from the proposal.
    /// Excludes file-check targets and deleted paths.
    pub fn companion_paths(&self) -> impl Iterator<Item = &Utf8Path> {
        self.companions.iter().map(Utf8PathBuf::as_path)
    }

    /// Project-relative names affected by staged analysis, including unchanged
    /// graph inputs and selected deletions. Not a file-check selection.
    pub fn staged_paths(&self) -> impl Iterator<Item = &Utf8Path> {
        self.paths
            .iter()
            .chain(&self.companions)
            .chain(&self.deleted)
            .map(Utf8PathBuf::as_path)
    }
}

/// The extracted paths and root stay private until staged checks finish.
/// A caller cannot substitute a checkout or a snapshot from another run.
pub struct PreparedSnapshot<'a> {
    submission: &'a Submission,
    project: &'a Utf8Path,
    filter: &'a PathFilter,
    view: Snapshot,
}

impl PreparedSnapshot<'_> {
    pub fn replaced_symlinks(&self) -> &[Utf8PathBuf] {
        &self.view.replaced_symlinks
    }

    pub fn into_snapshot(self) -> Snapshot {
        self.view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GraphInput::{Complete, Prefix};

    #[test]
    fn only_unchanged_companions_can_be_shortened() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let filter = PathFilter::compile(&[], &[])?;
        let bytes = [0, 1, 255, 10].repeat(262_144);
        let base = Manifest::from([("partner".into(), bytes.clone())]);
        let mut proposed = base.clone();
        proposed.insert("selected".into(), vec![7; 32]);
        let mut input = Submission::from_manifests(root, base, proposed)?;
        let context_only = input
            .prepare_graph_inputs(root, &filter, [|_: &Utf8Path| Some(GraphInput::Companion)])?
            .into_snapshot();
        assert_eq!(context_only.companion_paths().next(), None);
        for git in [false, true] {
            if git {
                git_output(root, &["init", "--quiet", "--template="])?;
                std::fs::write(root.join("partner"), &bytes)?;
                let oid = git_output(root, &["hash-object", "-w", "--no-filters", "partner"])?;
                input.files.insert(
                    SubmissionPath::try_from(Utf8PathBuf::from("partner"))?,
                    Blob::Git {
                        mode: "100644".into(),
                        oid: oid.trim().into(),
                    },
                );
                std::fs::remove_file(root.join("partner"))?;
            }
            for (other, expected) in [(Prefix(2), 17), (Prefix(19), 19), (Complete, bytes.len())] {
                let graphs = [Prefix(17), other].map(|input| move |_: &Utf8Path| Some(input));
                let snapshot = input
                    .prepare_graph_inputs(root, &filter, graphs)?
                    .into_snapshot();
                assert_eq!(std::fs::read(snapshot.root.join("selected"))?, [7; 32]);
                assert_eq!(
                    std::fs::read(snapshot.root.join("partner"))?,
                    bytes[..expected]
                );
            }
        }
        Ok(())
    }
}
