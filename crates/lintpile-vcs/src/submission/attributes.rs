//! Resolve versioned attributes only. Neither --cached nor --source alone
//! excludes local info/attributes, global attributes or the operator's index.
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use lintpile_core::{rule::GitTextFile, PathFilter};

use super::{Blob, Inventory, Submission};

impl Submission {
    pub fn git_text_files(
        &self,
        project: &Utf8Path,
        filter: &PathFilter,
        extensions: &[&str],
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
        let proposed = resolve(&self.root, &self.files, &paths)?;
        let mut selected = Vec::new();
        let previous = if paths
            .iter()
            .zip(&proposed)
            .any(|((path, _), policy)| policy.is_some() && !self.changes.contains_key(*path))
        {
            resolve(&self.root, &self.base_attributes, &paths)?
        } else {
            Vec::new()
        };
        for (i, (&(path, oid), policy)) in paths.iter().zip(proposed).enumerate() {
            let Some(export_crlf) = policy else { continue };
            // An unrelated edit to the same attributes file isn't a new hazard.
            if !self.changes.contains_key(path) && previous.get(i) == Some(&policy) {
                continue;
            }
            selected.push((
                oid,
                GitTextFile {
                    path: path.strip_prefix(prefix)?.to_owned(),
                    prefix: Vec::new(),
                    export_crlf,
                },
            ));
        }
        read_prefixes(&self.root, selected)
    }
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
    let temp = tempfile::tempdir()?;
    let work = Utf8Path::from_path(temp.path()).context("non-UTF8 attributes workspace")?;
    ensure!(
        isolated(work)
            .args(["init", "--quiet", "--template="])
            .output()?
            .status
            .success(),
        "cannot initialize isolated Git attributes workspace"
    );
    for path in attrs {
        let Blob::Git { mode, oid } = &files[&path] else {
            anyhow::bail!("missing Git attribute blob")
        };
        std::fs::create_dir_all(
            work.join(&path)
                .parent()
                .context("invalid attributes path")?,
        )?;
        crate::copy_index_blob(root, work, &path, mode, oid)?;
    }
    // Bound the repeated path/value output of one check-attr invocation.
    let mut policies = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(1024) {
        policies.extend(query(work, chunk)?);
    }
    Ok(policies)
}

fn query(work: &Utf8Path, paths: &[(&Utf8Path, &str)]) -> Result<Vec<Option<bool>>> {
    let mut input = tempfile::tempfile()?;
    for (path, _) in paths {
        write!(input, "{path}\0")?;
    }
    input.rewind()?;
    let out = isolated(work)
        .args(["check-attr", "-z", "--stdin"])
        .args(ATTRS)
        .stdin(input)
        .output()?;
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

// One raw object stream, keeping only the header even for large assets.
fn read_prefixes(root: &Utf8Path, selected: Vec<(&str, GitTextFile)>) -> Result<Vec<GitTextFile>> {
    if selected.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = tempfile::tempfile()?;
    for (oid, _) in &selected {
        writeln!(input, "{oid}")?;
    }
    input.rewind()?;
    let mut child = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["cat-file", "--batch"])
        .stdin(input)
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| {
        let mut stream = BufReader::new(child.stdout.take().context("missing Git blob stream")?);
        let mut files = Vec::new();
        for (oid, mut file) in selected {
            let mut header = String::new();
            stream.read_line(&mut header)?;
            let size: u64 = header
                .trim_end()
                .strip_prefix(&format!("{oid} blob "))
                .context("missing staged asset blob")?
                .parse()?;
            let mut blob = stream.by_ref().take(size);
            blob.by_ref().take(16).read_to_end(&mut file.prefix)?;
            io::copy(&mut blob, &mut io::sink())?;
            let mut end = [0];
            stream.read_exact(&mut end)?;
            ensure!(end == *b"\n", "invalid staged asset blob");
            files.push(file);
        }
        Ok(files)
    })();
    ensure!(child.wait()?.success(), "cannot read staged asset blobs");
    result
}
