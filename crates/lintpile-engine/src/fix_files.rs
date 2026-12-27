//! Validate each candidate before generating a patch or replacing its source.
use std::fs;
use std::time::Duration;

use anyhow::Result;
use camino::Utf8Path;
use lintpile_core::{FileMetadata, LintpileConfig};
use lintpile_telemetry::RunMetrics;
use lintpile_vcs::VcsProvider;
use tracing::info_span;

use crate::autofix::{converge_with_baseline, FixNotice, FixReason};
use crate::{cache, Engine, FileFixSummary, FixCandidate, RunOptions};

impl Engine {
    pub(super) fn apply_converged_fixes(
        &self,
        fix_candidates: Vec<FixCandidate>,
        config: &LintpileConfig,
        vcs: &dyn VcsProvider,
        options: &RunOptions,
        metrics: &mut RunMetrics,
    ) -> (Vec<FileFixSummary>, Vec<FixNotice>) {
        let _fix_span = info_span!("lintpile::autofix", files = fix_candidates.len()).entered();
        let mut summaries = Vec::new();
        let mut notices = Vec::new();
        for candidate in fix_candidates {
            match self.fix_file(&candidate, config, vcs, options, &mut notices) {
                Ok(Some(summary)) => {
                    metrics.fixes_applied += summary.edits_applied;
                    metrics.fix_passes_total += summary.passes;
                    summaries.push(summary);
                }
                Ok(None) => {}
                Err(failure) => {
                    notices.push(failure);
                    if !options.dry_run {
                        break;
                    }
                }
            }
        }
        (summaries, notices)
    }

    fn fix_file(
        &self,
        candidate: &FixCandidate,
        config: &LintpileConfig,
        vcs: &dyn VcsProvider,
        options: &RunOptions,
        notices: &mut Vec<FixNotice>,
    ) -> Result<Option<FileFixSummary>, FixNotice> {
        let (path, rel, meta, expected) = candidate;
        let initial = fs::read(path)
            .map_err(|e| FixNotice::refused(rel, FixReason::ReadFailed, e.to_string()))?;
        if cache::DiskCache::file_fingerprint(&initial, meta) != *expected {
            return Err(FixNotice::refused(
                rel,
                FixReason::SourceChanged,
                "Source changed during analysis",
            ));
        }
        let before = options.preview_diff.then(|| initial.clone());
        let mut conv = converge_with_baseline(
            path,
            rel,
            initial,
            meta,
            &self.linters,
            config,
            options.unsafe_fixes,
            options.max_fix_passes,
            options.baseline.as_ref(),
        );
        if !conv.converged {
            let failure = conv.notices.pop().unwrap_or_else(|| {
                FixNotice::refused(rel, FixReason::PassLimit, "Fixes did not converge")
            });
            notices.extend(conv.notices);
            return Err(failure);
        }
        notices.extend(conv.notices);
        if !conv.changed {
            return Ok(None);
        }
        let diff = before
            .map(|original| unified_diff(rel, &original, &conv.final_bytes))
            .transpose()?;
        if !options.dry_run {
            replace_file(path, meta, expected, &conv.final_bytes, vcs).map_err(
                |WriteFailure(reason, error)| FixNotice::refused(rel, reason, error.to_string()),
            )?;
        }
        Ok(Some(FileFixSummary {
            diff,
            rel_path: rel.clone(),
            edits_applied: conv.edits_applied,
            passes: conv.passes,
            converged: conv.converged,
            oscillated: conv.oscillated,
            dry_run: options.dry_run,
        }))
    }
}

fn unified_diff(path: &Utf8Path, before: &[u8], after: &[u8]) -> Result<String, FixNotice> {
    let text_error = |e: std::str::Utf8Error| {
        FixNotice::refused(path, FixReason::PreviewUnavailable, e.to_string())
    };
    let old = std::str::from_utf8(before).map_err(text_error)?;
    let new = std::str::from_utf8(after).map_err(text_error)?;
    let path = path.as_str().replace(std::path::MAIN_SEPARATOR, "/");
    let header = |side: &str| {
        let name = format!("{side}/{path}");
        if name.contains(['\\', '"']) || name.chars().any(char::is_control) {
            format!("{name:?}")
        } else {
            name
        }
    };
    Ok(similar::TextDiff::configure()
        .timeout(Duration::from_secs(1))
        .diff_lines(old, new)
        .unified_diff()
        .header(&header("a"), &header("b"))
        .missing_newline_hint(true)
        .to_string())
}

struct WriteFailure(FixReason, anyhow::Error);

impl From<std::io::Error> for WriteFailure {
    fn from(error: std::io::Error) -> Self {
        Self(FixReason::WriteFailed, error.into())
    }
}

fn replace_file(
    path: &Utf8Path,
    meta: &FileMetadata,
    expected: &str,
    bytes: &[u8],
    vcs: &dyn VcsProvider,
) -> Result<(), WriteFailure> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing file parent"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    let changed = || {
        WriteFailure(
            FixReason::SourceChanged,
            anyhow::anyhow!("Source changed before replacement"),
        )
    };
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(changed());
    }
    vcs.prepare_for_edit(path)
        .map_err(|e| WriteFailure(FixReason::PreparationFailed, e))?;
    let current = fs::symlink_metadata(path)?;
    if !current.is_file() {
        return Err(changed());
    }
    let permissions = current.permissions();
    if permissions.readonly() {
        return Err(WriteFailure(
            FixReason::ReadOnly,
            anyhow::anyhow!("File is read-only"),
        ));
    }
    tmp.as_file().set_permissions(permissions)?;
    if !fs::symlink_metadata(path)?.is_file()
        || cache::DiskCache::file_fingerprint(&fs::read(path)?, meta) != expected
    {
        return Err(changed());
    }
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use camino::Utf8PathBuf;
    use lintpile_files::FilesLinter;
    use lintpile_vcs::ChangeScope;
    use tempfile::tempdir;

    struct Checkout<'a> {
        root: &'a Utf8Path,
        prepare: &'a (dyn Fn(&Utf8Path) -> Result<()> + Sync),
    }

    impl VcsProvider for Checkout<'_> {
        fn kind(&self) -> lintpile_core::VcsSetting {
            lintpile_core::VcsSetting::None
        }
        fn root(&self) -> &Utf8Path {
            self.root
        }
        fn changed_files(&self, _: &ChangeScope) -> Result<Vec<Utf8PathBuf>> {
            Ok(Vec::new())
        }
        fn prepare_for_edit(&self, path: &Utf8Path) -> Result<()> {
            assert_eq!(path, self.root.join("main.py"));
            assert_eq!(fs::read_dir(self.root)?.count(), 2);
            (self.prepare)(path)
        }
    }

    fn preview_then_apply(
        root: &Utf8Path,
        prepare: impl Fn(&Utf8Path) -> Result<()> + Sync,
        refusal: Option<FixReason>,
    ) {
        let path = root.join("main.py");
        let engine = Engine::new(vec![Box::new(FilesLinter::new())]);
        let cfg = LintpileConfig::default();
        let options = RunOptions {
            apply_fixes: true,
            unsafe_fixes: true,
            ..RunOptions::default()
        };
        let preview = || {
            let vcs = Checkout {
                root,
                prepare: &|_| panic!("preview requested checkout"),
            };
            let result = engine
                .run(
                    root,
                    &cfg,
                    &vcs,
                    &RunOptions {
                        dry_run: true,
                        preview_diff: true,
                        ..options.clone()
                    },
                )
                .unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"x = 1");
            assert_eq!(fs::read_dir(root).unwrap().count(), 1);
            assert_eq!(result.fix_summaries.len(), 1);
            let summary = &result.fix_summaries[0];
            assert!(summary.dry_run);
            assert_eq!(summary.rel_path, "main.py");
            summary.diff.clone().unwrap()
        };
        let diff = preview();
        assert!(diff.contains("+x = 1\n"));
        assert_eq!(preview(), diff);

        let vcs = Checkout {
            root,
            prepare: &prepare,
        };
        let result = engine
            .run_with_fix_report(root, &cfg, &vcs, &options)
            .unwrap();
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
        if let Some(reason) = refusal {
            assert_eq!(result.fix_notices.len(), 1);
            let notice = &result.fix_notices[0];
            assert_eq!(notice.file, "main.py");
            assert_eq!(notice.action, crate::autofix::FixAction::Refused);
            assert_eq!(notice.reason, reason);
            assert!(result.fix_summaries.is_empty());
            assert_eq!(result.metrics.fixes_applied, 0);
        } else {
            assert!(result.fix_notices.is_empty());
            assert_eq!(result.fix_summaries.len(), 1);
            assert_eq!(result.fix_summaries[0].rel_path, "main.py");
            assert_eq!(result.metrics.fixes_applied, 1);
            assert_eq!(fs::read(&path).unwrap(), b"x = 1\n");
            assert!(engine
                .run(root, &cfg, &vcs, &options)
                .unwrap()
                .fix_summaries
                .is_empty());
            assert_eq!(fs::read(&path).unwrap(), b"x = 1\n");
        }
    }

    #[test]
    fn interrupted_checkout_and_competing_edit_preserve_the_current_bytes() {
        let dir = tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let path = root.join("main.py");
        fs::write(&path, b"x = 1").unwrap();
        preview_then_apply(
            root,
            |_| anyhow::bail!("checkout interrupted"),
            Some(FixReason::PreparationFailed),
        );
        assert_eq!(fs::read(&path).unwrap(), b"x = 1");
        preview_then_apply(
            root,
            |path| Ok(fs::write(path, b"x = 2")?),
            Some(FixReason::SourceChanged),
        );
        assert_eq!(fs::read(&path).unwrap(), b"x = 2");
    }

    #[test]
    fn killing_the_writer_before_replacement_preserves_the_source() -> Result<()> {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        use std::time::Instant;

        const CHILD_ROOT: &str = "LINTPILE_TEST_KILL_WRITER_ROOT";
        if let Some(dir) = std::env::var_os(CHILD_ROOT) {
            let control = Utf8PathBuf::try_from(dir)?;
            let root = control.join("project");
            fs::create_dir(&root)?;
            fs::File::create_new(root.join("main.py"))?.write_all(b"x = 1")?;
            preview_then_apply(
                &root,
                |_| {
                    // prepare_for_edit runs after sync_all, before persist. The parent
                    // never writes to this pipe; losing the parent also unblocks us.
                    fs::File::create_new(control.join("ready"))?;
                    std::io::stdin().read_exact(&mut [0])?;
                    anyhow::bail!("unexpected input from parent")
                },
                None,
            );
            anyhow::bail!("writer returned without being killed");
        }

        let dir = tempdir()?;
        let control = Utf8Path::from_path(dir.path()).unwrap();
        let ready = control.join("ready");
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "fix_files::tests::killing_the_writer_before_replacement_preserves_the_source",
            ])
            .env(CHILD_ROOT, control)
            .stdin(Stdio::piped())
            .spawn()?;
        let start = Instant::now();
        while !ready.try_exists()? {
            if let Some(status) = child.try_wait()? {
                anyhow::bail!("writer exited before checkout: {status}");
            }
            if start.elapsed() > Duration::from_secs(30) {
                child.kill()?;
                child.wait()?;
                anyhow::bail!("writer never reached checkout");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        child.kill()?;
        assert!(!child.wait()?.success());

        let root = control.join("project");
        assert_eq!(fs::read(root.join("main.py"))?, b"x = 1");
        let entries = fs::read_dir(&root)?.collect::<std::io::Result<Vec<_>>>()?;
        assert_eq!(entries.len(), 2);
        let leftover = entries.iter().find(|e| e.file_name() != "main.py").unwrap();
        assert_eq!(fs::read(leftover.path())?, b"x = 1\n");
        fs::remove_file(leftover.path())?;
        // A new engine can preview and apply the same fix after the writer dies.
        preview_then_apply(&root, |_| Ok(()), None);
        Ok(())
    }

    #[test]
    fn checkout_must_leave_a_writable_file() {
        let dir = tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let path = root.join("main.py");
        fs::write(&path, b"x = 1").unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut locked = permissions.clone();
        locked.set_readonly(true);
        preview_then_apply(
            root,
            |path| Ok(fs::set_permissions(path, locked.clone())?),
            Some(FixReason::ReadOnly),
        );
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(fs::read(&path).unwrap(), b"x = 1");
        preview_then_apply(
            root,
            |path| Ok(fs::set_permissions(path, permissions.clone())?),
            None,
        );
    }

    #[test]
    fn checkout_substituting_a_directory_is_refused() {
        let dir = tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap().join("project");
        fs::create_dir(&root).unwrap();
        let original = dir.path().join("original");
        let path = root.join("main.py");
        fs::write(&path, b"x = 1").unwrap();
        preview_then_apply(
            &root,
            |path| {
                fs::rename(path, &original)?;
                fs::create_dir(path)?;
                Ok(())
            },
            Some(FixReason::SourceChanged),
        );
        assert!(path.is_dir());
        assert_eq!(fs::read(original).unwrap(), b"x = 1");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn checkout_substituting_a_symlink_to_identical_bytes_is_refused() {
        let dir = tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap().join("project");
        fs::create_dir(&root).unwrap();
        let target = dir.path().join("target");
        let link = dir.path().join("link");
        let path = root.join("main.py");
        fs::write(&path, b"x = 1").unwrap();
        fs::write(&target, b"x = 1").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        if let Err(error) = std::os::windows::fs::symlink_file(&target, &link) {
            if error.raw_os_error() == Some(1314) {
                // ERROR_PRIVILEGE_NOT_HELD
                eprintln!("Skipping symlink substitution: {error}");
                return;
            }
            panic!("creating symlink: {error}");
        }
        preview_then_apply(
            &root,
            |path| {
                fs::remove_file(path)?;
                fs::rename(&link, path)?;
                Ok(())
            },
            Some(FixReason::SourceChanged),
        );
        assert!(path.is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"x = 1");
        assert_eq!(fs::read(target).unwrap(), b"x = 1");
    }
}
