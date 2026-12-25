use super::{fs, project, run, Path, Value};

fn violations(root: &Path, paths: &[&str]) -> Vec<String> {
    let mut args = vec!["check", "--shadow", "--format", "agent"];
    args.extend(paths);
    let report = run(root, &args, 0);
    let json: Value = serde_json::from_str(&report).expect("agent JSON");
    let mut files: Vec<_> = json["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .filter(|f| f["rule_id"] == "arch/forbidden-dependency")
        .map(|f| {
            f["file"]
                .as_str()
                .expect("manifest path")
                .replace('\\', "/")
        })
        .collect();
    files.sort();
    files
}

#[test]
fn unity_assemblies_respect_import_roots_in_full_and_selected_graphs() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[[linters.arch.boundaries]]\nfrom = '*'\nforbid = ['Base']\n",
    )
    .unwrap();
    let paths = [
        "Assets/Source~/Deep/A.asmdef",
        "Assets/Version~Copy/B.asmdef",
        "Packages/com.example/Source~/C.asmdef",
        "Tools/Source~/D.asmdef",
    ];
    for path in paths {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let name = file.file_stem().unwrap().to_str().unwrap();
        fs::write(
            &file,
            format!(r#"{{"name":"{name}","references":["Base"]}}"#),
        )
        .unwrap();
    }
    let base = "Assets/Base.asmdef";
    fs::write(root.join(base), r#"{"name":"Base"}"#).unwrap();
    assert_eq!(violations(root, &[]), paths);

    fs::create_dir(root.join("ProjectSettings")).unwrap();
    fs::write(
        root.join("ProjectSettings/ProjectVersion.txt"),
        "m_EditorVersion: 6000.7.1f1\n",
    )
    .unwrap();
    let visible = [paths[1], paths[3]];
    assert_eq!(violations(root, &[]), visible);
    assert_eq!(violations(root, &[base]), visible);
    assert_eq!(violations(root, &[paths[0]]), Vec::<String>::new());

    fs::rename(root.join("Assets/Source~"), root.join("Assets/Source")).unwrap();
    assert_eq!(
        violations(root, &[base]),
        ["Assets/Source/Deep/A.asmdef", paths[1], paths[3]]
    );
}

#[test]
fn unity_assemblies_filter_only_asmdefs_for_valid_unity_targets() {
    let dir = project();
    let root = dir.path();
    fs::create_dir_all(root.join("Assets/Source~")).unwrap();
    let assembly = "Assets/Source~/A.asmdef";
    let plugin = "Assets/Source~/P.uplugin";
    fs::write(root.join(assembly), r#"{"name":"A","references":["Base"]}"#).unwrap();
    fs::write(root.join(plugin), r#"{"Plugins":[{"Name":"Base"}]}"#).unwrap();
    for (target, expected) in [
        ("Unreal = '5.5'", vec![assembly, plugin]),
        ("unity = 'invalid'", vec![assembly, plugin]),
        ("Unity = '2022.3'", vec![plugin]),
    ] {
        fs::write(
            root.join("lintpile.toml"),
            format!(
                "[targets]\n{target}\n[[linters.arch.boundaries]]\nfrom = '*'\nforbid = ['Base']\n"
            ),
        )
        .unwrap();
        assert_eq!(violations(root, &[]), expected, "{target}");
    }
}
