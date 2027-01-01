fn scan(file: FileContext, ctx: WorkspaceContext) {
    // ruleid: project/absolute-rule-path
    let _ = Location::file(file.abs_path.clone());
    // ruleid: project/absolute-rule-path
    let _ = Location::file(file.abs_path.to_owned());
    // ruleid: project/absolute-rule-path
    let _ = Location::file(file.abs_path.as_str());
    // ruleid: project/absolute-rule-path
    let _ = ctx.fs.exists(&file.abs_path);
    // ruleid: project/absolute-rule-path
    let _ = ctx.fs.metadata(file.abs_path.as_path());
    // ruleid: project/absolute-rule-path
    let _ = ctx.fs.read_bytes(&file.abs_path);
    // ruleid: project/absolute-rule-path
    let _ = ctx.fs.read_dir(&file.abs_path);
    // ruleid: project/absolute-rule-path
    let _ = ctx.fs.read_prefix(
        &file.abs_path,
        64,
    );
    // ok: project/absolute-rule-path
    let _ = Location::file(file.rel_path.clone());
    // ok: project/absolute-rule-path
    let _ = ctx.fs.read_bytes(&file.rel_path);
    // ok: project/absolute-rule-path
    let _ = ctx.fs.read_prefix(&file.rel_path, file.abs_path.as_str().len());
    // ok: project/absolute-rule-path
    let _ = ctx.fs.exists(file.abs_path.strip_prefix(&ctx.root).unwrap());
    // ok: project/absolute-rule-path
    let _ = ctx.cache.exists(&file.abs_path);
    // ok: project/absolute-rule-path
    let _ = Location::file(file.abs_path.file_name().unwrap());
    // ok: project/absolute-rule-path
    let _ = "Location::file(file.abs_path)";
    // ruleid: project/absolute-rule-path
    let _ = Location::file(file.abs_path);
}
