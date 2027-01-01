fn check(ctx: FileContext, workspace: WorkspaceContext) {
    // ruleid: project/snapshot-path
    let _ = ctx.rel_path
        .metadata();
    // ok: project/snapshot-path
    let _ = workspace.fs.exists(&ctx.rel_path);
    // ok: project/snapshot-path
    let _ = ctx.rel_path.file_name();
}
