use super::{fs, run, run_json};

#[test]
fn byte_roles_survive_preview_apply_and_repeat() {
    const PPM: &[u8] = b"P6\n2 1\n255\nAB\r\nCD";
    const BUFFER: &[u8] = b"ABC\rDEFGHIJ\n";
    for scoped in [true, false] {
        let dir = super::project_with(&[
            ("lintpile.toml", b"[workspace]\nvcs='none'\n[linters.files]\nline_ending='lf'\n".as_slice()),
            ("tile.dat", PPM),
            ("mesh.gltf", b"{\"asset\":{\"version\":\"2.0\"},\"buffers\":[{\"uri\":\"%63olors.bin\",\"byteLength\":12}]}\n"),
            ("colors.bin", BUFFER),
            ("other.bin", BUFFER),
            ("dialogue.txt", b"P6 dialogue\r\n"),
            ("plain.ppm", b"P3\n1 1\n255\n0 1 2"),
        ]);
        let root = dir.path();
        for flags in [
            vec![],
            vec!["--diff", "--unsafe-fixes"],
            vec!["--unsafe-fixes"],
            vec!["--unsafe-fixes"],
        ] {
            let mut args = vec!["fix"];
            args.extend(flags);
            if scoped {
                args.extend([
                    "colors.bin",
                    "other.bin",
                    "tile.dat",
                    "plain.ppm",
                    "dialogue.txt",
                ]);
            }
            let out = run(root, &args, 0);
            if args.contains(&"--diff") {
                assert!(
                    out.contains("other.bin")
                        && !out.contains("colors.bin")
                        && !out.contains("tile.dat"),
                    "{out}"
                );
            }
            assert_eq!(fs::read(root.join("colors.bin")).unwrap(), BUFFER);
            assert_eq!(fs::read(root.join("tile.dat")).unwrap(), PPM);
        }
        assert_eq!(fs::read(root.join("other.bin")).unwrap(), b"ABC\nDEFGHIJ\n");
        assert_eq!(
            fs::read(root.join("dialogue.txt")).unwrap(),
            b"P6 dialogue\n"
        );
        assert_eq!(
            fs::read(root.join("plain.ppm")).unwrap(),
            b"P3\n1 1\n255\n0 1 2\n"
        );
    }
}

#[test]
fn byte_roles_follow_the_snapshot_not_cached_buffer_proposals() {
    let model = b"{\"asset\":{\"version\":\"2.0\"},\"buffers\":[{\"uri\":\"../colors.dat\",\"byteLength\":12}]}\n";
    let repo = super::TestRepo::new(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\n[linters.files]\nline_ending='lf'\n".as_slice(),
        ),
        ("models/mesh.gltf", model),
        ("colors.dat", b"ABCDEFGHIJK\n"),
    ]);
    repo.git(&["add", "."]);
    repo.commit_fixture("base");
    let root = repo.root();
    fs::write(root.join("colors.dat"), b"ABC\rDEFGHIJ\n").unwrap();
    repo.git(&["add", "colors.dat"]);
    let check = |scope, protected| {
        let report = run_json(root, &["check", "--format", "json", scope], 0);
        assert_eq!(report["metrics"]["files_scanned"], 1);
        let hit = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["rule_id"] == "files/line-endings")
            .unwrap();
        assert!(hit["fix"].is_object());
        assert_eq!(
            hit["fix_withheld"] == "byte_sensitive",
            protected,
            "{report}"
        );
    };
    check("colors.dat", true);
    fs::write(root.join("models/mesh.gltf"), b"{}\n").unwrap();
    check("colors.dat", false);
    check("--staged", true);
    fs::write(root.join("models/mesh.gltf"), model).unwrap();
    check("colors.dat", true);
}

#[test]
fn byte_roles_require_an_available_model_not_a_buffer_suffix() {
    let original = b"ABC\r\nDEFGHI\n";
    let model = b"{\"asset\":{\"version\":\"2.0\"},\"buffers\":[{\"uri\":\"Assets/colors.bin\",\"byteLength\":12}]}\n";
    let dir = super::project_with(&[
        ("mesh.GLTF", model.as_slice()),
        ("Assets/colors.bin", original),
    ]);
    let root = dir.path();
    let path = root.join("Assets/colors.bin");
    let policy = |limit| {
        fs::write(root.join("lintpile.toml"), format!("[workspace]\nvcs='none'\nmax_text_read_bytes={limit}\n[linters.files]\nline_ending='lf'\n")).unwrap();
    };
    policy(model.len());
    for name in ["Assets/colors.bin", "assets/COLORS.bin"] {
        if root.join(name).exists() {
            run(root, &["fix", "--unsafe-fixes", name], 0);
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }
    policy(model.len() - 1);
    let report = run_json(
        root,
        &[
            "check",
            "--no-cache",
            "--format",
            "json",
            "Assets/colors.bin",
        ],
        0,
    );
    assert_eq!(report["metrics"]["files_scanned"], 1);
    let hits = report["diagnostics"].as_array().unwrap();
    assert!(hits.iter().any(|d| d["rule_id"] == "files/line-endings"
        && d["fix"].is_object()
        && d.get("fix_withheld").is_none()));
    assert_eq!(fs::read(path).unwrap(), original);
}
