fn check(ctx: &FileContext, name: &str) {
    // ruleid: project/manual-markdown-detection
    let _ = ctx.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
    // ruleid: project/manual-markdown-detection
    let _ = ctx.rel_path.extension() == Some("MaRkDoWn");
    // ruleid: project/manual-markdown-detection
    let _ = ctx.extension() != Some("MD");
    // ok: project/manual-markdown-detection
    let _ = ctx.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdx"));
    // ok: project/manual-markdown-detection
    let _ = ctx.extension().is_some_and(|_| name.eq_ignore_ascii_case("md"));
    // ok: project/manual-markdown-detection
    let _ = ctx.is_markdown();
}
