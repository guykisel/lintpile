use super::{command, fs, project, Value};

#[test]
fn trace_setup_reports_destination_errors_and_flushes_a_valid_trace() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    fs::create_dir(root.join("reports")).unwrap();
    let check = |path: &str| {
        command(root)
            .env("LINTPILE_LOG", "info")
            .args([
                "check",
                "--trace-perf",
                path,
                "--no-cache",
                "--vcs",
                "none",
                "main.rs",
            ])
            .output()
            .unwrap()
    };
    let good = check("reports/nested/trace.json");
    assert!(good.status.success(), "{good:?}");
    let bytes = fs::read(root.join("reports/nested/trace.json")).unwrap();
    let events: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
    assert!(events
        .iter()
        .any(|e| e["name"] == "lintpile::run" && e["ph"] == "B"));

    for path in ["reports", "main.rs/trace.json"] {
        let bad = check(path);
        assert_eq!(bad.status.code(), Some(2), "{bad:?}");
        let stderr = String::from_utf8(bad.stderr).unwrap();
        assert!(
            stderr.contains("telemetry init error") && stderr.contains(path),
            "{stderr}"
        );
        assert!(!stderr.contains("panicked"));
        assert_eq!(bad.stdout, b"");
    }
    assert!(root.join("reports").is_dir());
    assert_eq!(
        fs::read(root.join("reports/nested/trace.json")).unwrap(),
        bytes
    );
    assert_eq!(fs::read(root.join("main.rs")).unwrap(), b"fn main() {}\n");
}
