fn check(ctx: FileContext) {
    // ruleid: project/snapshot-path
    let _ = ctx.abs_path.exists();
    // ruleid: project/snapshot-path
    let _ = ctx.abs_path.canonicalize_utf8();
    // ok: project/snapshot-path
    let _ = ctx.abs_path.is_absolute();
    // ok: project/snapshot-path
    let _ = "ctx.abs_path.exists()";
}
