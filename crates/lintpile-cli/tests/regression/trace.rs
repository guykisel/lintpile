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

#[test]
fn trace_never_replaces_source_policy_or_summary_input() {
    let dir = project();
    let root = dir.path();
    let game = root.join("game");
    fs::create_dir(&game).unwrap();
    let policy = fs::read(root.join("lintpile.toml")).unwrap();
    fs::write(game.join("hero.txt"), b"hero").unwrap();
    fs::write(game.join("capture.json"), b"[]\n").unwrap();
    fs::hard_link(game.join("capture.json"), game.join("alias.json")).unwrap();
    for (trace, args) in [
        ("./hero.txt", ["check", "hero.txt"]),
        ("../lintpile.toml", ["check", "hero.txt"]),
        ("alias.json", ["trace-summary", "capture.json"]),
        ("capture.json", ["trace-summary", "absent.json"]),
    ] {
        let result = command(&game)
            .args(["--trace-perf", trace])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(fs::read(game.join("hero.txt")).unwrap(), b"hero");
        assert_eq!(fs::read(root.join("lintpile.toml")).unwrap(), policy);
        assert_eq!(fs::read(game.join("capture.json")).unwrap(), b"[]\n");
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(trace),
            "{result:?}"
        );
    }
}

#[test]
fn trace_rejects_shared_new_outputs_before_either_file_opens() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("main.rs"), b"fn main() {}\n").unwrap();
    for flag in ["--output", "--write-baseline"] {
        let result = command(root)
            .args([
                "check",
                "main.rs",
                "--trace-perf",
                "out/log.json",
                flag,
                "./out/log.json",
            ])
            .output()
            .unwrap();
        assert!(!root.join("out/log.json").exists());
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(flag),
            "{result:?}"
        );
    }
    let ok = command(root)
        .args([
            "check",
            "main.rs",
            "--format",
            "json",
            "--trace-perf",
            "out/log.json",
            "--output",
            "log.json",
        ])
        .output()
        .unwrap();
    assert!(ok.status.success(), "{ok:?}");
    let read = |file: &str| -> Value {
        serde_json::from_slice(&fs::read(root.join(file)).unwrap()).unwrap()
    };
    assert!(read("log.json")["diagnostics"].is_array());
    assert!(read("out/log.json").is_array());
}

#[test]
fn telemetry_cannot_append_to_the_running_trace() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[telemetry]\nenabled=true\njsonl_path='./capture.json'\n",
    )
    .unwrap();
    fs::write(root.join("hero.txt"), b"hero").unwrap();
    for action in ["check", "fix"] {
        let result = command(root)
            .args([action, "hero.txt", "--trace-perf", "capture.json"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("telemetry.jsonl_path"),
            "{result:?}"
        );
        assert_eq!(fs::read(root.join("hero.txt")).unwrap(), b"hero");
        let capture = root.join("capture.json");
        let _: Vec<Value> = serde_json::from_slice(&fs::read(&capture).unwrap()).unwrap();
        fs::remove_file(capture).unwrap();
    }
}
