use std::collections::BTreeSet;
use std::env;
use std::process::Command;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use tracing::debug;
use vetkit_core::VcsSetting;

/// Scope for querying modified files from a VCS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeScope {
    /// Working tree changes (modified, added, untracked/reconciled).
    WorkingTree,
    /// Staged / pending-submit changes (e.g. git index or pending CL).
    Staged,
    /// Changes relative to a base ref / revision / changelist.
    SinceRef(String),
}

/// Pluggable VCS interface supporting Git, Perforce, Epic's Lore, and arbitrary filesystems.
pub trait VcsProvider: Send + Sync {
    fn kind(&self) -> VcsSetting;
    fn root(&self) -> &Utf8Path;

    /// Returns workspace-relative paths of files changed in `scope`.
    fn changed_files(&self, scope: &ChangeScope) -> Result<Vec<Utf8PathBuf>>;

    /// Prepares a file for writing prior to applying autofixes.
    /// For Perforce and Lore, this checks out read-only files (`p4 edit` / `lore edit`).
    fn prepare_for_edit(&self, _abs_path: &Utf8Path) -> Result<()> {
        Ok(())
    }
}

/// Detects or instantiates the configured VCS provider rooted at or above `start_dir`.
pub fn detect_provider(start_dir: &Utf8Path, setting: VcsSetting) -> Result<Box<dyn VcsProvider>> {
    match setting {
        VcsSetting::None => Ok(Box::new(FsProvider::new(start_dir.to_path_buf()))),
        VcsSetting::Git => {
            let root =
                find_upward(start_dir, ".git", false).unwrap_or_else(|| start_dir.to_path_buf());
            Ok(Box::new(GitProvider::new(root)))
        }
        VcsSetting::Perforce => {
            let root = find_perforce_root(start_dir).unwrap_or_else(|| start_dir.to_path_buf());
            Ok(Box::new(PerforceProvider::new(root)))
        }
        VcsSetting::Lore => {
            let root =
                find_upward(start_dir, ".lore", false).unwrap_or_else(|| start_dir.to_path_buf());
            Ok(Box::new(LoreProvider::new(root)))
        }
        VcsSetting::Auto => Ok(auto_detect_provider(start_dir)),
    }
}

fn find_perforce_root(start_dir: &Utf8Path) -> Option<Utf8PathBuf> {
    let custom = env::var("P4CONFIG")
        .ok()
        .filter(|name| Utf8Path::new(name).file_name() == Some(name.as_str()));
    start_dir
        .ancestors()
        .find(|dir| {
            custom
                .iter()
                .map(String::as_str)
                .chain([".p4config", "p4config.txt"])
                .any(|name| dir.join(name).is_file())
        })
        .map(Utf8Path::to_path_buf)
}

fn auto_detect_provider(start_dir: &Utf8Path) -> Box<dyn VcsProvider> {
    let p4 = find_perforce_root(start_dir);
    for dir in start_dir.ancestors() {
        if dir.join(".lore").exists() {
            return Box::new(LoreProvider::new(dir.to_path_buf()));
        }
        if dir.join(".git").exists() {
            return Box::new(GitProvider::new(dir.to_path_buf()));
        }
        if p4.as_deref() == Some(dir) {
            return Box::new(PerforceProvider::new(dir.to_path_buf()));
        }
    }
    if env::var_os("P4CLIENT").is_some_and(|name| !name.is_empty()) {
        return Box::new(PerforceProvider::new(start_dir.to_path_buf()));
    }
    Box::new(FsProvider::new(start_dir.to_path_buf()))
}

fn find_upward(start: &Utf8Path, marker: &str, must_be_file: bool) -> Option<Utf8PathBuf> {
    let mut cur = Some(start);
    while let Some(dir) = cur {
        let candidate = dir.join(marker);
        let hit = if must_be_file {
            candidate.is_file()
        } else {
            candidate.exists()
        };
        if hit {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn run_vcs_cmd(bin: &str, root: &Utf8Path, args: &[&str]) -> Result<String> {
    let output = Command::new(bin)
        .current_dir(root.as_std_path())
        .args(args)
        .output()
        .with_context(|| format!("failed to execute `{bin} {}`", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`{bin} {}` failed: {}", args.join(" "), stderr.trim());
    }
    String::from_utf8(output.stdout).context("VCS returned non-UTF-8 paths")
}

/// Plain filesystem fallback when running outside any VCS.
#[derive(Debug, Clone)]
pub struct FsProvider {
    root: Utf8PathBuf,
}

impl FsProvider {
    pub fn new(root: Utf8PathBuf) -> Self {
        Self { root }
    }
}

impl VcsProvider for FsProvider {
    fn kind(&self) -> VcsSetting {
        VcsSetting::None
    }

    fn root(&self) -> &Utf8Path {
        &self.root
    }

    fn changed_files(&self, _scope: &ChangeScope) -> Result<Vec<Utf8PathBuf>> {
        bail!("--changed/--staged/--since require a VCS (git, perforce, or lore); none detected")
    }
}

/// Git VCS provider.
#[derive(Debug, Clone)]
pub struct GitProvider {
    root: Utf8PathBuf,
}

impl GitProvider {
    pub fn new(root: Utf8PathBuf) -> Self {
        Self { root }
    }
}

impl VcsProvider for GitProvider {
    fn kind(&self) -> VcsSetting {
        VcsSetting::Git
    }

    fn root(&self) -> &Utf8Path {
        &self.root
    }

    fn changed_files(&self, scope: &ChangeScope) -> Result<Vec<Utf8PathBuf>> {
        let mut files = BTreeSet::new();
        let mut collect = |args: &[&str]| -> Result<()> {
            let raw = run_vcs_cmd("git", &self.root, args)?;
            files.extend(raw.split_terminator('\0').map(Utf8PathBuf::from));
            Ok(())
        };
        match scope {
            ChangeScope::WorkingTree => {
                collect(&["diff", "--name-only", "-z", "--diff-filter=ACMR"])?;
                collect(&[
                    "diff",
                    "--cached",
                    "--name-only",
                    "-z",
                    "--diff-filter=ACMR",
                ])?;
                collect(&["ls-files", "--others", "--exclude-standard", "-z"])?;
            }
            ChangeScope::Staged => collect(&[
                "diff",
                "--cached",
                "--name-only",
                "-z",
                "--diff-filter=ACMR",
            ])?,
            ChangeScope::SinceRef(base) => collect(&[
                "diff",
                "--name-only",
                "-z",
                "--diff-filter=ACMR",
                "--end-of-options",
                &format!("{base}...HEAD"),
                "--",
            ])?,
        }
        Ok(files.into_iter().collect())
    }
}

/// Own a temporary, read-only analysis view until report snippets have been rendered.
#[derive(Debug, Clone)]
pub struct GitSnapshot {
    _dir: std::sync::Arc<tempfile::TempDir>,
    pub root: Utf8PathBuf,
    pub paths: Vec<Utf8PathBuf>,
}

impl GitSnapshot {
    pub fn staged(
        git_root: &Utf8Path,
        project: &Utf8Path,
        filter: &vetkit_core::PathFilter,
    ) -> Result<Self> {
        // Raw records carry immutable blob IDs. Neither checkout filters nor subsequent
        // working-tree edits should affect the contents of a staged check.
        let raw = run_vcs_cmd(
            "git",
            git_root,
            &[
                "diff",
                "--cached",
                "--raw",
                "--no-abbrev",
                "--no-renames",
                "-z",
                "--diff-filter=AMTU",
            ],
        )?;
        let dir = tempfile::tempdir()?;
        let root = Utf8PathBuf::try_from(dir.path().to_path_buf())?;
        let mut paths = Vec::new();
        let mut records = raw.split_terminator('\0');
        while let Some(header) = records.next() {
            let rel = Utf8Path::new(records.next().context("missing staged path")?);
            anyhow::ensure!(
                rel.as_std_path()
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
                "invalid staged path {rel}"
            );
            let full = git_root.join(rel);
            let Ok(path) = full.strip_prefix(project) else {
                continue;
            };
            if !filter.matches(path) {
                continue;
            }
            let mut fields = header.split_whitespace();
            let mode = fields.nth(1).context("missing staged mode")?;
            let oid = fields.nth(1).context("missing staged object")?;
            anyhow::ensure!(fields.next() != Some("U"), "unmerged staged path {path}");
            if mode == "160000" {
                continue;
            }
            copy_index_blob(git_root, &root, path, mode, oid)?;
            paths.push(path.to_path_buf());
        }
        Ok(Self {
            _dir: std::sync::Arc::new(dir),
            root,
            paths,
        })
    }

    /// Include unchanged graph inputs without adding them to the requested paths.
    pub fn include_manifests(
        &self,
        git_root: &Utf8Path,
        project: &Utf8Path,
        filter: &vetkit_core::PathFilter,
        is_manifest: impl Fn(&Utf8Path) -> bool,
    ) -> Result<()> {
        let selected: BTreeSet<_> = self.paths.iter().map(Utf8PathBuf::as_path).collect();
        let index = run_vcs_cmd("git", git_root, &["ls-files", "--stage", "-z"])?;
        for record in index.split_terminator('\0') {
            let (header, rel) = record.split_once('\t').context("missing index path")?;
            let full = git_root.join(rel);
            let Ok(path) = full.strip_prefix(project) else {
                continue;
            };
            if !is_manifest(path) || selected.contains(path) || !filter.matches(path) {
                continue;
            }
            let mut fields = header.split_whitespace();
            let mode = fields.next().context("missing index mode")?;
            let oid = fields.next().context("missing index object")?;
            anyhow::ensure!(fields.next() == Some("0"), "unmerged manifest {path}");
            if mode != "160000" {
                copy_index_blob(git_root, &self.root, path, mode, oid)?;
            }
        }
        Ok(())
    }
}

fn copy_index_blob(
    git_root: &Utf8Path,
    root: &Utf8Path,
    path: &Utf8Path,
    mode: &str,
    oid: &str,
) -> Result<()> {
    anyhow::ensure!(
        path.as_std_path()
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "invalid index path {path}"
    );
    anyhow::ensure!(
        matches!(mode, "100644" | "100755"),
        "unsupported staged file mode {mode} for {path}"
    );
    let dest = root.join(path);
    std::fs::create_dir_all(dest.parent().context("missing snapshot parent")?)?;
    let output = std::fs::File::create_new(&dest)?;
    let status = Command::new("git")
        .current_dir(git_root)
        .args(["cat-file", "blob", oid])
        .stdout(output)
        .status()?;
    anyhow::ensure!(status.success(), "could not read staged blob for {path}");
    #[cfg(unix)]
    if mode == "100755" {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Perforce (Helix Core / `p4`) VCS provider.
#[derive(Debug, Clone)]
pub struct PerforceProvider {
    root: Utf8PathBuf,
}

impl PerforceProvider {
    pub fn new(root: Utf8PathBuf) -> Self {
        Self { root }
    }
}

impl VcsProvider for PerforceProvider {
    fn kind(&self) -> VcsSetting {
        VcsSetting::Perforce
    }

    fn root(&self) -> &Utf8Path {
        &self.root
    }

    fn changed_files(&self, scope: &ChangeScope) -> Result<Vec<Utf8PathBuf>> {
        // Unlike opened, fstat returns clientFile in local filesystem syntax.
        match scope {
            ChangeScope::WorkingTree | ChangeScope::Staged => {
                let args = ["-ztag", "fstat", "-Ro", "-T", "clientFile", "..."];
                parse_p4_paths(&self.root, &run_vcs_cmd("p4", &self.root, &args)?)
            }
            ChangeScope::SinceRef(cl) => {
                perforce_since(&self.root, cl, |args| run_vcs_cmd("p4", &self.root, args))
            }
        }
    }

    fn prepare_for_edit(&self, abs_path: &Utf8Path) -> Result<()> {
        debug!(path = %abs_path, "checking out file via p4 edit");
        let _ = run_vcs_cmd("p4", &self.root, &["edit", abs_path.as_str()])?;
        Ok(())
    }
}

fn perforce_since(
    root: &Utf8Path,
    cl: &str,
    mut p4: impl FnMut(&[&str]) -> Result<String>,
) -> Result<Vec<Utf8PathBuf>> {
    let base = cl
        .strip_prefix('@')
        .unwrap_or(cl)
        .parse::<u32>()
        .context("Perforce --since requires a numeric base changelist")?;
    let first = base
        .checked_add(1)
        .context("Perforce base changelist is too large")?;
    if base != 0 {
        // -e is inclusive. A gap can return a later submission, so compare the number.
        let number = base.to_string();
        let found = p4(&[
            "-ztag",
            "-F",
            "%change%",
            "changes",
            "-s",
            "submitted",
            "-e",
            &number,
            "-r",
            "-m",
            "1",
        ])?;
        if found.trim() != number {
            bail!("Perforce --since requires a visible submitted changelist, got {base}");
        }
    }
    let range = format!("...@{first},#head");
    let output = p4(&["-ztag", "fstat", "-T", "clientFile,headAction", &range])?;
    let mut files = BTreeSet::new();
    let mut lines = output.lines();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let rel = p4_client_path(root, line)?;
        let action = lines
            .next()
            .and_then(|s| s.strip_prefix("... headAction "))
            .context("expected headAction for mapped p4 fstat record")?;
        match action {
            "delete" | "move/delete" => {}
            "add" | "edit" | "move/add" | "branch" | "integrate" => {
                if !root.join(&rel).is_file() {
                    bail!("missing mapped Perforce file: {rel} ({action})");
                }
                files.insert(rel);
            }
            _ => bail!("unexpected Perforce headAction for {rel}: {action}"),
        }
    }
    Ok(files.into_iter().collect())
}

fn p4_client_path(root: &Utf8Path, line: &str) -> Result<Utf8PathBuf> {
    let path = line
        .strip_prefix("... clientFile ")
        .context("expected a local clientFile from p4 fstat")?;
    let rel = Utf8Path::new(path)
        .strip_prefix(root)
        .context("p4 fstat returned a path outside the workspace")?;
    if rel.as_str().is_empty() || rel.components().any(|part| part.as_str() == "..") {
        bail!("invalid workspace-relative path from p4 fstat");
    }
    Ok(rel.to_path_buf())
}

fn parse_p4_paths(root: &Utf8Path, output: &str) -> Result<Vec<Utf8PathBuf>> {
    output
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| p4_client_path(root, line))
        .collect::<Result<BTreeSet<_>>>()
        .map(|files| files.into_iter().collect())
}

/// Epic Games' Lore VCS provider (extensible CLI adapter).
///
/// Honors `VETKIT_LORE_BIN` (defaults to `lore`) so studios can point to custom wrapper binaries.
#[derive(Debug, Clone)]
pub struct LoreProvider {
    root: Utf8PathBuf,
    bin: String,
}

impl LoreProvider {
    pub fn new(root: Utf8PathBuf) -> Self {
        let bin = env::var("VETKIT_LORE_BIN").unwrap_or_else(|_| "lore".to_string());
        Self { root, bin }
    }
}

impl VcsProvider for LoreProvider {
    fn kind(&self) -> VcsSetting {
        VcsSetting::Lore
    }

    fn root(&self) -> &Utf8Path {
        &self.root
    }

    fn changed_files(&self, scope: &ChangeScope) -> Result<Vec<Utf8PathBuf>> {
        let args: Vec<&str> = match scope {
            ChangeScope::WorkingTree | ChangeScope::Staged => vec!["status", "--short"],
            ChangeScope::SinceRef(rev) => vec!["diff", "--name-only", rev.as_str()],
        };
        let out = run_vcs_cmd(&self.bin, &self.root, &args)?;
        let files: BTreeSet<Utf8PathBuf> = out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|line| Utf8PathBuf::from(line.split_whitespace().last().unwrap_or(line)))
            .collect();
        Ok(files.into_iter().collect())
    }

    fn prepare_for_edit(&self, abs_path: &Utf8Path) -> Result<()> {
        debug!(path = %abs_path, "preparing file for edit via lore");
        let _ = run_vcs_cmd(&self.bin, &self.root, &["edit", abs_path.as_str()])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perforce_since_requires_an_exact_submission_before_accepting_empty_ranges() {
        let root = Utf8Path::new("workspace");
        for invalid in ["bad", "4294967295"] {
            assert!(perforce_since(root, invalid, |_| panic!("unexpected p4 call")).is_err());
        }
        for unresolved in ["", "4\n"] {
            assert!(perforce_since(root, "3", |args| {
                assert!(args.contains(&"submitted"));
                Ok(unresolved.into())
            })
            .is_err());
        }
        let mut calls = 0;
        let files = perforce_since(root, "@2", |args| {
            calls += 1;
            if calls == 1 {
                assert!(args.contains(&"2"));
                return Ok("2\r\n".into());
            }
            assert_eq!(args.last(), Some(&"...@3,#head"));
            Ok(String::new())
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(files, Vec::<Utf8PathBuf>::new());
    }

    #[test]
    fn perforce_since_checks_every_live_mapping_and_skips_deletes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = Utf8Path::from_path(temp.path()).unwrap();
        std::fs::write(root.join("new asset.py"), "pass\n")?;
        let records = format!(
            "... clientFile {root}/old.py\r\n... headAction move/delete\r\n\r\n\
             ... clientFile {root}/gone.py\n... headAction delete\n\n\
             ... clientFile {root}/new asset.py\n... headAction move/add\n\n"
        );
        let scan = |extra: &str| {
            perforce_since(root, "0", |args| {
                assert_eq!(args.last(), Some(&"...@1,#head"));
                Ok(format!("{records}{extra}"))
            })
        };
        assert_eq!(scan("")?, [Utf8PathBuf::from("new asset.py")]);
        assert!(scan("... depotFile //depot/unmapped.py").is_err());
        let missing = format!("... clientFile {root}/missing.py\n");
        assert!(scan(&missing).is_err());
        for action in ["add", "edit", "move/add", "branch", "integrate", "unknown"] {
            let error = scan(&format!("{missing}... headAction {action}")).unwrap_err();
            assert!(error.to_string().contains("missing.py"));
        }
        Ok(())
    }

    #[test]
    fn perforce_distinguishes_empty_and_unmapped_results() {
        let root = Utf8Path::new("workspace");
        assert_eq!(parse_p4_paths(root, "").unwrap(), Vec::<Utf8PathBuf>::new());
        for invalid in [
            "... depotFile //depot/file.py",
            "... clientFile //fixture/file.py",
            "... clientFile workspace/../other.py",
            "... clientFile workspace",
        ] {
            assert!(parse_p4_paths(root, invalid).is_err());
        }
        let records =
            "... clientFile workspace/new asset.py\r\n\r\n... clientFile workspace/new asset.py\n";
        assert_eq!(
            parse_p4_paths(root, records).unwrap(),
            [Utf8PathBuf::from("new asset.py")]
        );
    }
}
