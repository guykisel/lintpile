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
    use lintpile_vcs::{ChangeScope, FsProvider};
    use tempfile::tempdir;

    struct InterruptEdit<'a> {
        root: &'a Utf8Path,
        competing: bool,
    }

    impl VcsProvider for InterruptEdit<'_> {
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
            assert_eq!(fs::read_dir(self.root)?.count(), 2);
            if !self.competing {
                anyhow::bail!("checkout interrupted");
            }
            fs::write(path, b"x = 2")?;
            Ok(())
        }
    }

    #[test]
    fn interrupted_replacement_preserves_source_and_cleans_up_temp_file() {
        let dir = tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let path = root.join("main.py");
        let engine = Engine::new(vec![Box::new(FilesLinter::new())]);
        let cfg = LintpileConfig::default();
        let options = RunOptions {
            apply_fixes: true,
            unsafe_fixes: true,
            ..RunOptions::default()
        };
        for (competing, reason, expected) in [
            (false, FixReason::PreparationFailed, "x = 1"),
            (true, FixReason::SourceChanged, "x = 2"),
        ] {
            fs::write(&path, "x = 1").unwrap();
            let vcs = InterruptEdit { root, competing };
            let preview = engine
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
            assert_eq!(preview.fix_summaries.len(), 1);
            assert_eq!(fs::read_to_string(&path).unwrap(), "x = 1");
            let result = engine
                .run_with_fix_report(root, &cfg, &vcs, &options)
                .unwrap();
            assert_eq!(result.fix_notices.last().unwrap().reason, reason);
            assert!(result.fix_summaries.is_empty());
            assert_eq!(result.metrics.fixes_applied, 0);
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
            assert_eq!(fs::read_dir(root).unwrap().count(), 1);
        }
        let permissions = fs::metadata(&path).unwrap().permissions();
        let mut locked = permissions.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked).unwrap();
        let result =
            engine.run_with_fix_report(root, &cfg, &FsProvider::new(root.to_owned()), &options);
        fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(
            result.unwrap().fix_notices.last().unwrap().reason,
            FixReason::ReadOnly
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "x = 2");
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }
}
