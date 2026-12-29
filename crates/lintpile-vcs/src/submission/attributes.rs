//! Resolve versioned attributes only. Neither --cached nor --source alone
//! excludes local info/attributes, global attributes or the operator's index.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, Write};
use std::process::Command;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use lintpile_core::{rule::GitTextFile, PathFilter};

use super::{Blob, Inventory, PreparedSnapshot, Snapshot, Submission};

const PREFIX_BYTES: u64 = 16;

impl PreparedSnapshot<'_> {
    /// Reuse selected raw blobs even when the policy applies to another path.
    pub fn git_text_files(&self, extensions: &[&str]) -> Result<Vec<GitTextFile>> {
        self.submission
            .text_files(self.project, self.filter, extensions, Some(&self.view))
    }
}

impl Submission {
    pub fn git_text_files(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        extensions: &[&str],
    ) -> Result<Vec<GitTextFile>> {
        self.text_files(project, filter, extensions, None)
    }

    fn text_files(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        extensions: &[&str],
        view: Option<&Snapshot>,
    ) -> Result<Vec<GitTextFile>> {
        let prefix = project.strip_prefix(&self.root)?;
        let changed: BTreeSet<_> = self
            .changes
            .keys()
            .filter(|p| p.file_name() == Some(".gitattributes"))
            .filter_map(|p| p.parent())
            .collect();
        if changed.is_empty()
            && !self.changes.keys().any(|p| {
                p.extension()
                    .is_some_and(|ext| extensions.iter().any(|x| ext.eq_ignore_ascii_case(x)))
            })
        {
            return Ok(Vec::new());
        }
        let paths: Vec<_> = self
            .files
            .iter()
            .filter_map(|(path, blob)| {
                let Blob::Git { mode, oid } = blob else {
                    return None;
                };
                let rel = path.strip_prefix(prefix).ok()?;
                let ext = rel.extension()?;
                (matches!(mode.as_str(), "100644" | "100755")
                    && extensions.iter().any(|x| ext.eq_ignore_ascii_case(x))
                    && filter.matches(rel)
                    && (self.changes.contains_key(path)
                        || path.ancestors().any(|dir| changed.contains(dir))))
                .then_some((path.as_path(), oid.as_str()))
            })
            .collect();
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut proposed =
            resolve(&self.root, &self.files, &paths).context("resolve proposed Git attributes")?;
        // Only unchanged assets facing conversion need a base comparison. Keep
        // each policy paired with its path, even when several paths share a blob.
        let (compare, policies): (Vec<_>, Vec<_>) = paths
            .iter()
            .copied()
            .zip(&mut proposed)
            .filter(|((path, _), policy)| policy.is_some() && !self.changes.contains_key(*path))
            .unzip();
        let previous = resolve(&self.root, &self.base_attributes, &compare)
            .context("resolve base Git attributes")?;
        for (policy, old) in policies.into_iter().zip(previous) {
            if *policy == old {
                *policy = None;
            }
        }
        let mut selected = Vec::new();
        for (&(path, oid), policy) in paths.iter().zip(proposed) {
            let Some(export_crlf) = policy else { continue };
            selected.push((
                oid,
                GitTextFile {
                    path: path.strip_prefix(prefix)?.to_owned(),
                    prefix: Vec::new(),
                    export_crlf,
                },
            ));
        }
        self.fill_prefixes(prefix, view, selected)
            .context("read staged file prefixes")
    }

    fn fill_prefixes(
        &self,
        project_prefix: &Utf8Path,
        view: Option<&Snapshot>,
        mut selected: Vec<(&str, GitTextFile)>,
    ) -> Result<Vec<GitTextFile>> {
        // Group only requested IDs. One blob may satisfy many independent
        // path policies; filling the original slots preserves their order.
        let mut pending = BTreeMap::new();
        for (oid, file) in &mut selected {
            pending
                .entry(*oid)
                .or_insert_with(Vec::new)
                .push(&mut file.prefix);
        }
        if let Some(view) = view {
            for path in &view.paths {
                if pending.is_empty() {
                    break;
                }
                let Some(Blob::Git { oid, .. }) = self.files.get(&project_prefix.join(path)) else {
                    continue;
                };
                if let Some(slots) = pending.remove(oid.as_str()) {
                    let source = view.root.join(path);
                    let context = || format!("read materialized prefix for {path}");
                    ensure!(
                        std::fs::symlink_metadata(&source)
                            .with_context(context)?
                            .is_file(),
                        "expected regular staged file {path}"
                    );
                    let mut file = std::fs::File::open(source).with_context(context)?;
                    fill(slots, &mut file).with_context(context)?;
                }
            }
        }
        super::batch::read(&self.root, pending.into_iter().collect(), fill)?;
        Ok(selected.into_iter().map(|(_, file)| file).collect())
    }
}

fn fill(mut slots: Vec<&mut Vec<u8>>, blob: &mut dyn Read) -> Result<()> {
    if let Some((first, rest)) = slots.split_first_mut() {
        blob.take(PREFIX_BYTES).read_to_end(first)?;
        for slot in rest {
            slot.clone_from(first);
        }
    }
    Ok(())
}

fn isolated(root: &Utf8Path) -> Command {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/no-global"))
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "-c",
            "core.attributesFile=.git/no-attributes",
            "-c",
            "core.ignoreCase=false",
        ]);
    cmd
}

const ATTRS: [&str; 5] = ["text", "eol", "crlf", "filter", "working-tree-encoding"];

// None: no demonstrated conversion. Some(true): explicit CRLF on export.
fn resolve(
    root: &Utf8Path,
    files: &Inventory,
    paths: &[(&Utf8Path, &str)],
) -> Result<Vec<Option<bool>>> {
    let attrs: BTreeSet<_> = paths
        .iter()
        .flat_map(|(path, _)| path.ancestors().skip(1))
        .map(|dir| dir.join(".gitattributes"))
        .filter(|p| files.contains_key(p))
        .collect();
    if attrs.is_empty() {
        return Ok(vec![None; paths.len()]);
    }
    let temp = tempfile::tempdir().context("create isolated attributes directory")?;
    let work = Utf8Path::from_path(temp.path()).context("non-UTF8 attributes workspace")?;
    ensure!(
        isolated(work)
            .args(["init", "--quiet", "--template="])
            .output()
            .context("run git init for isolated attributes")?
            .status
            .success(),
        "cannot initialize isolated Git attributes workspace"
    );
    let mut requests = Vec::new();
    for path in &attrs {
        let Blob::Git { mode, oid } = &files[path] else {
            anyhow::bail!("missing Git attribute blob")
        };
        std::fs::create_dir_all(
            work.join(path)
                .parent()
                .context("invalid attributes path")?,
        )
        .context("create Git attributes parent directories")?;
        requests.push((oid.as_str(), (path.as_path(), mode.as_str())));
    }
    super::batch::copy(root, work, requests)?;
    // Bound the repeated path/value output of one check-attr invocation.
    let mut policies = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(1024) {
        policies.extend(query(work, chunk)?);
    }
    Ok(policies)
}

fn query(work: &Utf8Path, paths: &[(&Utf8Path, &str)]) -> Result<Vec<Option<bool>>> {
    let mut input = tempfile::tempfile().context("create git check-attr input")?;
    for (path, _) in paths {
        write!(input, "{path}\0").context("write git check-attr input")?;
    }
    input.rewind().context("rewind git check-attr input")?;
    let out = isolated(work)
        .args(["check-attr", "-z", "--stdin"])
        .args(ATTRS)
        .stdin(input)
        .output()
        .context("run git check-attr")?;
    ensure!(
        out.status.success() && out.stderr.is_empty(),
        "incomplete versioned Git attribute evaluation"
    );
    let mut fields = out.stdout.split(|b| *b == 0);
    let mut policies = Vec::new();
    for (path, _) in paths {
        let mut values = [&b""[..]; 5];
        for (name, value) in ATTRS.iter().zip(&mut values) {
            ensure!(
                fields.next() == Some(path.as_str().as_bytes())
                    && fields.next() == Some(name.as_bytes()),
                "unexpected Git attribute record"
            );
            *value = fields.next().context("missing Git attribute value")?;
        }
        let [text, eol, legacy, filter, encoding] = values;
        let absent = |s: &[u8]| matches!(s, b"unspecified" | b"unset");
        let forced = text == b"set"
            || (text == b"unspecified"
                && legacy == b"unspecified"
                && matches!(eol, b"crlf" | b"lf"));
        policies.push((forced && absent(filter) && absent(encoding)).then_some(eol == b"crlf"));
    }
    ensure!(
        fields.next() == Some(&b""[..]) && fields.next().is_none(),
        "invalid Git attribute response"
    );
    Ok(policies)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::submission::{Manifest, SubmissionPath};

    #[test]
    fn direct_and_prepared_queries_reject_an_unrelated_project() -> Result<()> {
        let input =
            Submission::from_manifests(Utf8Path::new("repo"), Manifest::new(), Manifest::new())?;
        let other = Utf8Path::new("other");
        let filter = PathFilter::compile(&[], &[])?;
        assert!(input.git_text_files(other, &filter, &["png"]).is_err());
        assert!(input
            .prepare_graphs(other, &filter, [|_: &Utf8Path| false])
            .is_err());
        Ok(())
    }

    #[test]
    fn only_selected_blobs_supply_prefixes_without_git() -> Result<()> {
        // An offline extraction provides the files, not a fallback Git repository.
        let root = Utf8Path::new("repo");
        let project = root.join("Game");
        let mut input = Submission::from_manifests(
            root,
            Manifest::new(),
            Manifest::from([
                ("Game/safe.png".into(), (0..32).collect()),
                ("Game/empty".into(), vec![]),
            ]),
        )?;
        let view = input.materialize(&project, &PathFilter::compile(&[], &[])?, |_| false)?;
        // Stand in for the object IDs used when copying these paths. Neither
        // ID is a valid Git request, so even an empty prefix must be reused.
        for (path, oid) in [("Game/safe.png", "a"), ("Game/empty", "b")] {
            input.files.insert(
                SubmissionPath::try_from(camino::Utf8PathBuf::from(path))?,
                Blob::Git {
                    mode: "100644".into(),
                    oid: oid.into(),
                },
            );
        }
        let read = || {
            let requests = [
                ("a", "one.png", true),
                ("b", "two.png", false),
                ("a", "three.apng", false),
            ]
            .into_iter()
            .map(|(oid, path, export_crlf)| {
                (
                    oid,
                    GitTextFile {
                        path: path.into(),
                        prefix: Vec::new(),
                        export_crlf,
                    },
                )
            })
            .collect();
            input.fill_prefixes(Utf8Path::new("Game"), Some(&view), requests)
        };
        let files = read()?;
        assert_eq!(files.len(), 3);
        assert_eq!(files[0].prefix, (0..16).collect::<Vec<_>>());
        assert_eq!(files[1].prefix, b"");
        assert_eq!(files[2].prefix, files[0].prefix);
        assert_eq!(files[2].path, "three.apng");
        assert!(files[0].export_crlf && !files[2].export_crlf);
        let donor = view.root.join("safe.png");
        std::fs::remove_file(&donor)?;
        let missing = read().err().unwrap();
        assert_eq!(
            missing.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::NotFound
        );
        std::fs::create_dir(donor)?;
        assert_eq!(
            read().err().unwrap().to_string(),
            "expected regular staged file safe.png"
        );
        Ok(())
    }
}
