fn check(ctx: FileContext, workspace: WorkspaceContext) {
    // ruleid: project/snapshot-path
    let _ = ctx.abs_path.exists();
    // ruleid: project/snapshot-path
    let _ = ctx.rel_path
        .metadata();
    // ruleid: project/snapshot-path
    let _ = ctx.abs_path.canonicalize_utf8();
    // ok: project/snapshot-path
    let _ = workspace.fs.exists(&ctx.rel_path);
    // ok: project/snapshot-path
    let _ = ctx.abs_path.is_absolute();
    // ok: project/snapshot-path
    let _ = ctx.rel_path.file_name();
    // ok: project/snapshot-path
    let _ = "ctx.abs_path.exists()";
}
