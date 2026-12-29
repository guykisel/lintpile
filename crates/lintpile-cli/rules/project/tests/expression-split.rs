fn check(expr: Node, source: &str) {
    // ruleid: project/expression-text-split
    let _ = expr.text().split_once("===");
    // ruleid: project/expression-text-split
    let _ = expr.text()
        .split_once("==");
    let text = expr.text();
    for op in ["===", "=="] {
        // ruleid: project/expression-text-split
        if let Some((left, right)) = text.split_once(op) {}
        // ok: project/expression-text-split
        let _ = source.split_once(op);
    }
    // ok: project/expression-text-split
    let _ = source.split_once("==");
    // ok: project/expression-text-split
    let _ = expr.text().split_once("=");
    // ok: project/expression-text-split
    let _ = expr.text().contains("==");
    // ok: project/expression-text-split
    let _ = expr.text();
    // ok: project/expression-text-split
    let _ = expr.text(key).split_once("==");
    // ok: project/expression-text-split
    let _ = "expr.text().split_once(\"===\")";
}

fn variations(expr: Node, separator: &str) {
    // ruleid: project/expression-text-split
    let _ = expr.text() /* preserve syntax */ .split_once("==");
    let text = expr.text();
    for op in ["===", "=="] {
        // ok: project/expression-text-split
        let _ = text.split_once(separator);
    }
    let text = expr.text();
    for op in [",", ":"] {
        // ok: project/expression-text-split
        let _ = text.split_once(op);
    }
    let text = load_config();
    for op in ["===", "=="] {
        // ok: project/expression-text-split
        let _ = text.split_once(op);
    }
}

fn locals(expr: Node) {
    let text = expr.text();
    // ruleid: project/expression-text-split
    let _ = text.split_once("==");
    let source = expr.text();
    checkpoint();
    // ruleid: project/expression-text-split
    let _ = source.split_once("===");
    let source = load_config();
    // ok: project/expression-text-split
    let _ = source.split_once("==");
    let source = expr.text();
    {
        let source = load_config();
        // ok: project/expression-text-split
        let _ = source.split_once("==");
    }
    let mut text = expr.text();
    text = load_config();
    // ok: project/expression-text-split
    let _ = text.split_once("==");
    let text = expr.text();
    replace!(text);
    // ok: project/expression-text-split
    let _ = text.split_once("==");
}
