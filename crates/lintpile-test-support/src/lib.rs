//! In-memory fixtures for native rule tests. Use only as a dev-dependency.

mod proposals;
mod reads;
pub use reads::PrefixReads;
pub mod unreal;
pub use proposals::{assert_proposals, Proposal};
use std::sync::Arc;

use lintpile_core::{
    FileContext, MemoryReadOnlyFs, ReadOnlyFs, WorkspaceContext, WorkspaceFileSummary,
};

/// Build a fresh snapshot from distinct project-relative paths in input order.
/// Mutate the returned summaries to test stale or incomplete snapshots.
#[track_caller]
pub fn workspace<'a>(inputs: impl IntoIterator<Item = (&'a str, Vec<u8>)>) -> WorkspaceContext {
    let mut fs = MemoryReadOnlyFs::new();
    let mut files = Vec::new();
    for (path, bytes) in inputs {
        let path = path.replace('\\', "/");
        let path = path.trim_start_matches("./");
        let file = FileContext::from_bytes(path.into(), path.into(), bytes);
        assert!(!fs.exists(&file.rel_path), "duplicate fixture path: {path}");
        files.push(WorkspaceFileSummary {
            abs_path: file.abs_path,
            rel_path: file.rel_path,
            is_binary: file.is_binary,
            size: file.bytes.len(),
            metadata: file.metadata.clone(),
        });
        fs.insert(path, file.bytes, file.metadata);
    }
    WorkspaceContext {
        script_calls: lintpile_core::script::ScriptCalls::default(),
        root: ".".into(),
        files,
        fs: Arc::new(fs),
    }
}

/// Exercise identical and conflicting summaries in both orders, without
/// changing the snapshot bytes. Restore the fixture between cases.
#[track_caller]
#[expect(
    clippy::expect_used,
    reason = "a missing test path would skip every assertion"
)]
pub fn with_duplicate_summaries(
    ctx: &mut WorkspaceContext,
    path: &str,
    mut check: impl FnMut(&WorkspaceContext),
) {
    let original = ctx
        .files
        .iter()
        .find(|f| f.rel_path == path)
        .expect("missing fixture path")
        .clone();
    let mut link = original.clone();
    link.metadata.is_symlink = true;
    for extra in [original, link] {
        ctx.files.push(extra);
        check(ctx);
        ctx.files.reverse();
        check(ctx);
        ctx.files.reverse();
        ctx.files.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_summary_cases_exercise_both_conflict_orders() {
        let mut ctx = workspace([("scene", vec![]), ("script", vec![])]);
        let mut seen = Vec::new();
        with_duplicate_summaries(&mut ctx, "scene", |case| {
            let files = &case.files;
            assert_eq!(files.len(), 3);
            assert_eq!(files[1].rel_path, "script");
            seen.push((files[0].metadata.is_symlink, files[2].metadata.is_symlink));
        });
        assert_eq!(
            seen,
            [(false, false), (false, false), (false, true), (true, false)]
        );
        assert_eq!(ctx.files.len(), 2);
        assert_eq!(ctx.files[0].rel_path, "scene");
    }

    #[test]
    fn summaries_and_reads_agree_for_text_and_binary() {
        let text = "café".as_bytes();
        let asset = b"\0\xff";
        let ws = workspace([("src/a.txt", text.to_vec()), ("a.bin", asset.to_vec())]);
        assert_eq!(ws.files.len(), 2);
        for (file, (path, bytes, binary)) in ws.files.iter().zip([
            ("src/a.txt", text, false),
            ("a.bin", asset.as_slice(), true),
        ]) {
            assert_eq!(file.rel_path, path);
            assert_eq!(file.abs_path, path);
            assert_eq!(file.is_binary, binary);
            assert_eq!(file.size, bytes.len());
            assert_eq!(file.metadata.size, bytes.len() as u64);
            assert_eq!(ws.fs.metadata(&file.rel_path).unwrap(), file.metadata);
            assert_eq!(ws.fs.read_bytes(&file.rel_path).unwrap(), bytes);
        }
    }

    #[test]
    #[should_panic(expected = "duplicate fixture path: src/a")]
    fn duplicate_paths_cannot_silently_replace_bytes() {
        workspace([("src/a", vec![1]), (".\\src\\a", vec![2])]);
    }
}
