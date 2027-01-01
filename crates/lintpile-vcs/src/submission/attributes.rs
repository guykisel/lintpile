//! Resolve versioned attributes only. Neither --cached nor --source alone
//! excludes local info/attributes, global attributes or the operator's index.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::process::Command;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use lintpile_core::{
    rule::{GitFilterBlob, GitFilterFile, GitTextFile},
    PathFilter,
};

use super::{Blob, Inventory, PreparedSnapshot, Snapshot, Submission};

const PREFIX_BYTES: usize = 16;

impl PreparedSnapshot<'_> {
    /// Reuse selected raw blobs even when the policy applies to another path.
    pub fn git_text_files(&self, extensions: &[&str]) -> Result<Vec<GitTextFile>> {
        Ok(self.git_attribute_files(extensions, None)?.0)
    }

    /// Share path selection, versioned policy and raw objects across consumers.
    pub fn git_attribute_files(
        &self,
        extensions: &[&str],
        driver: Option<&str>,
    ) -> Result<(Vec<GitTextFile>, Vec<GitFilterFile>)> {
        self.submission.attribute_files(
            self.project,
            self.filter,
            extensions,
            driver,
            Some(&self.view),
        )
    }
}

impl Submission {
    pub fn git_text_files(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        extensions: &[&str],
    ) -> Result<Vec<GitTextFile>> {
        Ok(self
            .attribute_files(project, filter, extensions, None, None)?
            .0)
    }

    fn attribute_files(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        extensions: &[&str],
        driver: Option<&str>,
        view: Option<&Snapshot>,
    ) -> Result<(Vec<GitTextFile>, Vec<GitFilterFile>)> {
        // check-attr also serializes Boolean states with these spellings.
        ensure!(
            !matches!(driver, Some("set" | "unset" | "unspecified")),
            "ambiguous Git filter driver name"
        );
        let prefix = project.strip_prefix(&self.root)?;
        let changed: BTreeSet<_> = self
            .changes
            .keys()
            .filter(|p| p.file_name() == Some(".gitattributes"))
            .filter_map(|p| p.parent())
            .collect();
        let wants_text = |path: &Utf8Path| {
            path.extension()
                .is_some_and(|ext| extensions.iter().any(|x| ext.eq_ignore_ascii_case(x)))
        };
        if driver.is_none() && changed.is_empty() && !self.changes.keys().any(|p| wants_text(p)) {
            return Ok(Default::default());
        }
        let paths: Vec<_> = self
            .files
            .iter()
            .filter_map(|(path, blob)| {
                let Blob::Git { mode, oid } = blob else {
                    return None;
                };
                let rel = path.strip_prefix(prefix).ok()?;
                (matches!(mode.as_str(), "100644" | "100755")
                    && (driver.is_some() || wants_text(rel))
                    && filter.matches(rel)
                    && (self.changes.contains_key(path)
                        || path.ancestors().any(|dir| changed.contains(dir))))
                .then_some((path.as_path(), oid.as_str()))
            })
            .collect();
        let mut proposed = resolve(&self.root, &self.files, &paths, driver)
            .context("resolve proposed Git attributes")?;
        // Unchanged paths can gain OR lose the selected driver. Text-only
        // consumers still compare only assets facing forced conversion.
        let (compare, policies): (Vec<_>, Vec<_>) = paths
            .iter()
            .copied()
            .zip(&mut proposed)
            .filter(|((path, _), policy)| {
                (driver.is_some() || policy.export_crlf.is_some())
                    && !self.changes.contains_key(*path)
            })
            .unzip();
        let previous = resolve(&self.root, &self.base_attributes, &compare, driver)
            .context("resolve base Git attributes")?;
        for (policy, old) in policies.into_iter().zip(previous) {
            if policy.export_crlf == old.export_crlf {
                policy.export_crlf = None;
            }
            if policy.matches_driver == old.matches_driver {
                policy.matches_driver = None;
            }
        }
        let mut text = Vec::new();
        let mut filters = Vec::new();
        for ((path, oid), policy) in paths.into_iter().zip(proposed) {
            let rel = path.strip_prefix(prefix)?;
            if let Some(export_crlf) = policy.export_crlf.filter(|_| wants_text(rel)) {
                text.push((
                    oid,
                    GitTextFile {
                        path: rel.to_owned(),
                        prefix: Vec::new(),
                        export_crlf,
                    },
                ));
            }
            if let Some(matches_driver) = policy.matches_driver {
                filters.push((
                    oid,
                    GitFilterFile {
                        path: rel.to_owned(),
                        matches_driver,
                        blob: GitFilterBlob::AtLeastOneKiB,
                    },
                ));
            }
        }
        self.fill_prefixes(prefix, view, text, filters)
            .context("read staged file prefixes")
    }

    fn fill_prefixes(
        &self,
        project_prefix: &Utf8Path,
        view: Option<&Snapshot>,
        mut text: Vec<(&str, GitTextFile)>,
        mut filters: Vec<(&str, GitFilterFile)>,
    ) -> Result<(Vec<GitTextFile>, Vec<GitFilterFile>)> {
        let mut pending = BTreeMap::<_, Slots>::new();
        for (oid, file) in &mut text {
            pending.entry(*oid).or_default().text.push(&mut file.prefix);
        }
        for (oid, file) in &mut filters {
            pending
                .entry(*oid)
                .or_default()
                .filters
                .push(&mut file.blob);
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
        // A filter-only edit can cover gigabytes of unchanged art. Avoid
        // streaming large objects just to discard everything after byte 1024.
        let ids: Vec<_> = pending
            .iter()
            .filter(|(_, slots)| slots.text.is_empty())
            .map(|(&id, _)| id)
            .collect();
        for id in super::batch::large_blobs(&self.root, &ids, FILTER_LIMIT as u64)? {
            pending.remove(id);
        }
        super::batch::read(&self.root, pending.into_iter().collect(), fill)?;
        Ok((
            text.into_iter().map(|(_, file)| file).collect(),
            filters.into_iter().map(|(_, file)| file).collect(),
        ))
    }
}

const FILTER_LIMIT: usize = 1024;

#[derive(Default)]
struct Slots<'a> {
    text: Vec<&'a mut Vec<u8>>,
    filters: Vec<&'a mut GitFilterBlob>,
}

fn fill(slots: Slots<'_>, blob: &mut dyn Read) -> Result<()> {
    let limit = if slots.filters.is_empty() {
        PREFIX_BYTES as u64
    } else {
        FILTER_LIMIT as u64
    };
    let mut bytes = [0; FILTER_LIMIT];
    let mut destination = bytes.as_mut_slice();
    std::io::copy(&mut blob.take(limit), &mut destination)?;
    let n = FILTER_LIMIT - destination.len();
    for slot in slots.text {
        slot.extend_from_slice(&bytes[..n.min(PREFIX_BYTES)]);
    }
    if n < bytes.len() {
        for slot in slots.filters {
            *slot = GitFilterBlob::Complete(bytes[..n].to_vec());
        }
    }
    Ok(())
}

struct Policy {
    export_crlf: Option<bool>,
    matches_driver: Option<bool>,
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

fn resolve(
    root: &Utf8Path,
    files: &Inventory,
    paths: &[(&Utf8Path, &str)],
    driver: Option<&str>,
) -> Result<Vec<Policy>> {
    let attrs: BTreeSet<_> = paths
        .iter()
        .flat_map(|(path, _)| path.ancestors().skip(1))
        .map(|dir| dir.join(".gitattributes"))
        .filter(|p| files.contains_key(p))
        .collect();
    if attrs.is_empty() {
        return Ok(paths
            .iter()
            .map(|_| Policy {
                export_crlf: None,
                matches_driver: driver.map(|_| false),
            })
            .collect());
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
        requests.push((
            oid.as_str(),
            (
                path.as_path(),
                mode.as_str(),
                lintpile_core::GraphInput::Complete,
            ),
        ));
    }
    super::batch::copy(root, work, requests)?;
    // Bound the repeated path/value output of one check-attr invocation.
    let mut policies = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(1024) {
        policies.extend(query(work, chunk, driver)?);
    }
    Ok(policies)
}

fn query(
    work: &Utf8Path,
    paths: &[(&Utf8Path, &str)],
    driver: Option<&str>,
) -> Result<Vec<Policy>> {
    let names = paths.iter().map(|(path, _)| path.as_str());
    let out = super::input::exchange(names, 0, |input| {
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
        Ok(out)
    })
    .context("git check-attr")?;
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
        policies.push(Policy {
            export_crlf: (forced && absent(filter) && absent(encoding)).then_some(eol == b"crlf"),
            matches_driver: driver.map(|name| filter == name.as_bytes()),
        });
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
    fn shared_reads_respect_each_consumers_limit() -> Result<()> {
        for size in [0, 16, 1023, 1024, 4096] {
            let bytes = vec![42; size];
            let mut source = bytes.as_slice();
            let mut prefix = Vec::new();
            let mut sample = GitFilterBlob::AtLeastOneKiB;
            fill(
                Slots {
                    text: vec![&mut prefix],
                    filters: vec![&mut sample],
                },
                &mut source,
            )?;
            assert_eq!(prefix, &bytes[..size.min(16)]);
            assert_eq!(source.len(), size.saturating_sub(1024));
            if size < 1024 {
                assert_eq!(sample, GitFilterBlob::Complete(bytes));
            } else {
                assert_eq!(sample, GitFilterBlob::AtLeastOneKiB);
            }
        }
        Ok(())
    }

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
            input.fill_prefixes(Utf8Path::new("Game"), Some(&view), requests, Vec::new())
        };
        let (files, _) = read()?;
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
