//! Stream raw Git blobs in request order. Paths stay out of the line protocol.
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;

pub(super) fn read<T>(
    root: &Utf8Path,
    requests: Vec<(&str, T)>,
    consume: impl FnMut(T, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    if requests.is_empty() {
        return Ok(());
    }
    // Spool IDs only: writing requests into a pipe before draining stdout
    // can deadlock when both pipe buffers fill.
    let mut input = io::BufWriter::new(tempfile::tempfile().context("create Git batch input")?);
    for (oid, _) in &requests {
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid Git object ID"
        );
        writeln!(input, "{oid}").context("write Git batch input")?;
    }
    input.rewind().context("flush and rewind Git batch input")?;
    let mut child = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["cat-file", "--batch", "--buffer"])
        .stdin(input.into_inner()?)
        .stdout(Stdio::piped())
        .spawn()
        .context("start git cat-file batch")?;
    let result = child
        .stdout
        .take()
        .context("missing Git blob stream")
        .and_then(|out| decode(BufReader::new(out), requests, consume));
    // Drop the pipe before waiting, including on an output file error.
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().context("wait for git cat-file batch")?;
    result.context("stream git cat-file batch")?;
    ensure!(status.success(), "cannot read staged blobs");
    Ok(())
}

fn decode<T>(
    mut stream: impl BufRead,
    requests: Vec<(&str, T)>,
    mut consume: impl FnMut(T, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let mut header = String::new();
    for (oid, item) in requests {
        header.clear();
        // At most a 64-character ID, type, decimal u64 and newline.
        stream.by_ref().take(96).read_line(&mut header)?;
        let size = header
            .strip_suffix('\n')
            .and_then(|s| s.strip_prefix(oid))
            .and_then(|s| s.strip_prefix(" blob "))
            .with_context(|| format!("missing or unexpected staged blob {oid}"))?
            .parse::<u64>()?;
        let mut blob = stream.by_ref().take(size);
        consume(item, &mut blob)?;
        // Prefix-only consumers still need to advance to the next record.
        io::copy(&mut blob, &mut io::sink())?;
        ensure!(blob.limit() == 0, "truncated staged blob {oid}");
        let mut end = [0];
        stream.read_exact(&mut end)?;
        ensure!(end == *b"\n", "invalid staged blob separator");
    }
    ensure!(stream.fill_buf()?.is_empty(), "extra Git blob output");
    Ok(())
}

pub(super) fn copy(
    root: &Utf8Path,
    work: &Utf8Path,
    requests: Vec<(&str, (&Utf8Path, &str))>,
) -> Result<()> {
    for (_, (path, mode)) in &requests {
        ensure!(
            matches!(*mode, "100644" | "100755"),
            "unsupported staged file mode {mode} for {path}"
        );
    }
    // No process to amortize for one file. Redirect directly rather than
    // spooling a request and piping the entire response through Lintpile.
    if let [(oid, (path, mode))] = requests.as_slice() {
        return write_file(&work.join(path), mode, |output| {
            let status = Command::new("git")
                .current_dir(root)
                .env("GIT_NO_LAZY_FETCH", "1")
                .args(["cat-file", "blob", oid])
                .stdout(output)
                .status()
                .context("run git cat-file for single staged file")?;
            ensure!(status.success(), "could not read staged blob for {path}");
            Ok(())
        });
    }
    read(root, requests, |(path, mode), blob| {
        write_file(&work.join(path), mode, |mut output| {
            io::copy(blob, &mut output).context("copy staged blob to snapshot")?;
            Ok(())
        })
    })
}

fn write_file(
    path: &Utf8Path,
    mode: &str,
    write: impl FnOnce(std::fs::File) -> Result<()>,
) -> Result<()> {
    write(std::fs::File::create_new(path).context("create staged file destination")?)?;
    #[cfg(unix)]
    if mode == "100755" {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_do_not_desynchronize_binary_empty_or_repeated_objects() -> Result<()> {
        let input = b"aa blob 5\n\0\n\xffab\nbb blob 0\n\naa blob 5\n\0\n\xffab\n";
        let mut bytes = Vec::new();
        decode(
            &input[..],
            vec![("aa", 1), ("bb", 4), ("aa", 10)],
            |limit, blob| {
                blob.take(limit).read_to_end(&mut bytes)?;
                Ok(())
            },
        )?;
        assert_eq!(bytes, b"\0\0\n\xffab");
        Ok(())
    }

    #[test]
    fn repeated_content_keeps_independent_paths_and_modes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = Utf8Path::from_path(temp.path()).unwrap();
        let data = [0, 10, 255, 13].repeat(32_768);
        for (name, mode) in [("first", "100644"), ("second", "100755")] {
            let path = root.join(name);
            write_file(&path, mode, |mut file| {
                file.write_all(&data)?;
                Ok(())
            })?;
            let error = write_file(&path, mode, |_| Ok(())).unwrap_err();
            assert_eq!(error.to_string(), "create staged file destination");
            assert_eq!(
                error.downcast_ref::<io::Error>().unwrap().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(std::fs::read(&path)?, data);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    path.metadata()?.permissions().mode() & 0o111 != 0,
                    mode == "100755"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn bad_or_incomplete_batch_never_succeeds() {
        for input in [
            "",
            "aa missing\n",
            "bb blob 0\n\n",
            "aa tree 0\n\n",
            "aa blob x\n\n",
            "aa blob 4\nab\n",
            "aa blob 2\nab",
            "aa blob 2\nab!",
            "aa blob 0\n\nextra",
        ] {
            assert!(
                decode(input.as_bytes(), vec![("aa", ())], |(), _| Ok(())).is_err(),
                "{input:?}"
            );
        }
    }
}
