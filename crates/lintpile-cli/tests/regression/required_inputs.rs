//! A missing prerequisite is not a repair, even with a warm cache or other findings.
use super::registration::{catalog, registration};
use super::{fs, project, run, run_json, Path, Value};

#[track_caller]
fn scan(root: &Path, extra: &[&str], code: i32) -> Value {
    let args = ["check", "--require-source", "--format", "json"];
    run_json(root, &[&args[..], extra].concat(), code)
}

// A gap can leave independent diagnostics on the same input. Specify them
// at the fixture, not by inferring them from a coverage counter.
struct Gap<'a> {
    bytes: &'a [u8],
    counter: &'a str,
    remaining: &'a [&'a str],
}

fn registered_ids<'a>(catalog: &'a [Value], report: &Value) -> Vec<&'a str> {
    report["diagnostics"]
        .as_array()
        .expect("diagnostic array")
        .iter()
        .map(|hit| registration(catalog, hit)["id"].as_str().expect("rule ID"))
        .collect()
}

fn verify_recovery(
    root: &Path,
    path: &str,
    violation: &[u8],
    gaps: &[Gap<'_>],
    repair: impl FnOnce(&Path),
    rules: &[&str],
) {
    let input = root.join(path);
    let baseline = root.join("saved.json");
    let save = ["--shadow", "--write-baseline", "saved.json"];
    fs::create_dir_all(input.parent().expect("project path")).expect("create fixture directory");
    fs::write(&input, violation).expect("write original");
    let original = scan(root, &save, 0);
    let entries = catalog(root);
    assert_eq!(registered_ids(&entries, &original), rules);
    let saved = fs::read(&baseline).expect("read original baseline");
    let snapshot: Value = serde_json::from_slice(&saved).expect("parse baseline");
    assert_eq!(
        snapshot["fingerprints"]
            .as_object()
            .expect("fingerprint counts")
            .len(),
        rules.len()
    );

    for gap in gaps {
        fs::write(&input, gap.bytes).expect("write unavailable case");
        let uncached = scan(root, &["--no-cache"], 1);
        let cold = scan(root, &[], 1);
        let warm = scan(root, &[], 1);
        assert_eq!(
            warm["metrics"]["cache_hits"],
            warm["metrics"]["files_scanned"]
        );
        assert_eq!(cold["metrics"]["source_coverage"][gap.counter], 1, "{cold}");
        assert_eq!(registered_ids(&entries, &uncached), gap.remaining);
        assert_eq!(uncached["diagnostics"], cold["diagnostics"]);
        assert_eq!(
            uncached["metrics"]["source_coverage"],
            cold["metrics"]["source_coverage"]
        );
        assert_eq!(
            warm["metrics"]["source_coverage"],
            cold["metrics"]["source_coverage"]
        );
        assert_eq!(warm["diagnostics"], cold["diagnostics"]);
        run(
            root,
            &["check", "--shadow", "--write-baseline", "saved.json"],
            2,
        );
        assert_eq!(fs::read(&baseline).expect("read preserved baseline"), saved);
    }

    fs::write(&input, violation).expect("restore original");
    assert_eq!(scan(root, &save, 0)["diagnostics"], original["diagnostics"]);
    assert_eq!(fs::read(&baseline).expect("read restored baseline"), saved);
    repair(&input);
    assert_eq!(scan(root, &save, 0)["diagnostics"], serde_json::json!([]));
    let repaired: Value =
        serde_json::from_slice(&fs::read(baseline).expect("read repaired baseline"))
            .expect("parse repaired baseline");
    assert_eq!(repaired["fingerprints"], serde_json::json!({}));
}

#[test]
fn localization_needs_bytes_not_utf8_even_to_decide_the_default_exemption() {
    let json = r#"{"FormatVersion":1,"Namespace":"","Children":[]}"#;
    let encode = |text: &str| {
        "\u{feff}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let manifest = "Plugins/P/Content/Localization/Game/Game.manifest";
    for (path, policy, text, remaining) in [
        (
            "Content/Localization/Game/fr/Game.archive",
            "[rules]\n'files/no-bom'='error'\n'files/utf8-encoding'='error'\n",
            json.to_owned(),
            &[][..],
        ),
        (manifest, "", json.replace("Format", "format"), &[][..]),
        (
            manifest,
            "[linters.files]\nmax_file_size_bytes=98\n",
            json.replace("Format", "format"),
            &["files/max-file-size"][..],
        ),
    ] {
        let dir = project();
        let root = dir.path();
        let config = format!("[workspace]\nvcs='none'\ncache_dir='.cache'\ninclude=['{path}']\nmax_text_read_bytes=98\n");
        fs::write(root.join("lintpile.toml"), format!("{config}{policy}")).unwrap();
        verify_recovery(
            root,
            path,
            &encode(&text),
            &[Gap {
                bytes: &encode(&format!("{text} ")),
                counter: "over_limit",
                remaining,
            }],
            |file| fs::write(file, format!("{text}\n")).unwrap(),
            &["files/no-bom", "files/utf8-encoding"],
        );

        fs::write(root.join("lintpile.toml"), &config).unwrap();
        fs::write(root.join(path), encode(json)).unwrap();
        assert_eq!(scan(root, &[], 0)["diagnostics"], serde_json::json!([]));
    }
}

#[test]
fn module_and_shader_coverage_does_not_depend_on_a_neighboring_pack() {
    let conflict = b"<<<<<<< HEAD\nconst hp = 1;\n=======\nconst hp = 2;\n>>>>>>> incoming\n";
    let mut binary = *conflict;
    binary[0] = 0;
    let mut invalid = *conflict;
    invalid[0] = 0xff;
    let limit = conflict.len();
    for (path, yaml) in [
        ("cook.mjs", false),
        ("cook.mjs", true),
        ("cook.hLsL", true),
        ("cook.usf", true),
        ("cook.USH", true),
        ("cook.shader", true),
    ] {
        let dir = project();
        let root = dir.path();
        fs::write(root.join("lintpile.toml"), format!("[workspace]\nvcs='none'\ncache_dir='.cache'\ninclude=['cook.*']\nmax_text_read_bytes={limit}\n[linters.yaml]\nenabled={yaml}\n")).unwrap();
        verify_recovery(
            root,
            path,
            conflict,
            &[
                Gap {
                    bytes: &[conflict.as_slice(), b"\n"].concat(),
                    counter: "over_limit",
                    remaining: &[],
                },
                Gap {
                    bytes: &binary,
                    counter: "binary",
                    remaining: &[],
                },
                Gap {
                    bytes: &invalid,
                    counter: "invalid_utf8",
                    remaining: &["files/utf8-encoding"],
                },
            ],
            |file| fs::write(file, b"const hp = 1;\n").unwrap(),
            &["files/no-merge-conflicts"],
        );
    }
}

#[cfg(feature = "arch")]
#[test]
fn duplicate_fields_keep_provable_edges_but_not_completion_evidence() {
    let dir = project();
    let root = dir.path();
    let config = "[workspace]\nvcs='none'\ninclude=['*.uplugin','*.asmdef']\n[linters.files]\nenabled=false\n[[linters.arch.boundaries]]\nfrom='Game'\nforbid=['A','B']\n";
    fs::write(root.join("lintpile.toml"), config).unwrap();
    let plugin = root.join("Game.uplugin");
    fs::write(
        root.join("Game.asmdef"),
        r#"{"name":"Game","references":["A"]}"#,
    )
    .unwrap();
    fs::write(
        &plugin,
        r#"{"Plugins":[{"Name":"A","Enabled":false},{"Name":"B","Enabled":false}]}"#,
    )
    .unwrap();
    let save = ["check", "--shadow", "--write-baseline", "saved.json"];
    run(root, &save, 0);
    let baseline = root.join("saved.json");
    let saved = fs::read(&baseline).unwrap();
    let original = scan(root, &[], 1);
    assert_eq!(
        original["metrics"]["source_coverage"]["partial_inventories"],
        0
    );
    assert_eq!(
        original["diagnostics"][0]["rule_id"],
        "arch/forbidden-dependency"
    );
    for ambiguous in [
        r#"{"Plugins":[{"Name":"A"}],"\u0050lugins":[{"Name":"B"}]}"#,
        r#"{"Plugins":[{"Name":"B"}],"Plugins":[{"Name":"A"}]}"#,
    ] {
        fs::write(&plugin, ambiguous).unwrap();
        for args in [&[][..], &["Game.asmdef"]] {
            let partial = scan(root, args, 1);
            assert_eq!(partial["diagnostics"], original["diagnostics"]);
            assert_eq!(
                partial["metrics"]["source_coverage"]["partial_inventories"],
                1
            );
        }
        run(root, &save, 2);
        assert_eq!(fs::read(&baseline).unwrap(), saved);
        assert!(
            run(root, &["check", "--require-source", "--format", "human"], 1)
                .contains("workspace inventory check(s) incomplete")
        );
    }
    fs::write(
        root.join("Game.asmdef"),
        r#"{"name":"Game","references":[]}"#,
    )
    .unwrap();
    assert_eq!(scan(root, &[], 1)["diagnostics"], serde_json::json!([]));
    fs::write(plugin, r#"{"Plugins":[]}"#).unwrap();
    scan(root, &["--write-baseline", "repaired.json"], 0);
}

#[cfg(feature = "arch")]
#[test]
fn an_unparsed_tool_is_not_a_reduction_in_game_coupling() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='none'\ncache_dir='.cache'\ninclude=['*.asmdef','Cargo.toml']\n[linters.arch]\nmax_nccd=1.0\n").unwrap();
    for (name, refs) in [
        ("A", "[\"B\"]"),
        ("B", "[\"C\"]"),
        ("C", "[\"D\"]"),
        ("D", "[]"),
    ] {
        fs::write(
            root.join(format!("{name}.asmdef")),
            format!("{{\"name\":\"{name}\",\"references\":{refs}}}\n"),
        )
        .unwrap();
    }
    let tool = b"[package]\nname='cook'\n[package.metadata]\nasset={kind='mesh' }\n";
    verify_recovery(
        root,
        "Cargo.toml",
        tool,
        &[
            Gap {
                bytes: b"[package]\nname='cook'\n[package.metadata]\nasset={kind='mesh',}\n",
                counter: "partial_inventories",
                remaining: &[],
            },
            Gap {
                bytes: b"[package\n",
                counter: "partial_inventories",
                remaining: &[],
            },
        ],
        |_| {
            fs::write(
                root.join("C.asmdef"),
                "{\"name\":\"C\",\"references\":[]}\n",
            )
            .unwrap();
        },
        &["arch/high-coupling-nccd"],
    );
}

#[cfg(feature = "arch")]
#[test]
fn disabled_import_does_not_block_a_baseline_for_an_oversized_asset_list() {
    let dir = project();
    let root = dir.path();
    let policy = "[workspace]\nvcs='none'\ninclude=['*.assetlist']\nmax_text_read_bytes=10\n[[linters.arch.forbidden_imports]]\nfiles=['*.assetlist']\npatterns=['EditorOnly']\nmessage='Editor asset'\n";
    let config = root.join("lintpile.toml");
    let input = root.join("menu.assetlist");
    fs::write(&config, policy).unwrap();
    fs::write(&input, "EditorOnly").unwrap();
    let hit = scan(root, &[], 1);
    assert_eq!(hit["diagnostics"][0]["rule_id"], "arch/forbidden-import");
    fs::write(&input, "EditorOnly\n").unwrap();
    let save = ["--write-baseline", "saved.json"];
    fs::write(
        &config,
        format!("{policy}[rules]\n'arch/forbidden-import'='off'\n"),
    )
    .unwrap();
    let quiet = scan(root, &save, 0);
    assert_eq!(quiet["metrics"]["source_coverage"]["over_limit"], 0);
    let baseline = root.join("saved.json");
    let saved = fs::read(&baseline).unwrap();
    fs::write(config, policy).unwrap();
    let gap = scan(root, &["menu.assetlist"], 1);
    assert_eq!(gap["metrics"]["source_coverage"]["over_limit"], 1);
    run(root, &["check", "--write-baseline", "saved.json"], 2);
    assert_eq!(fs::read(baseline).unwrap(), saved);
}

#[test]
fn identifier_gaps_survive_muting_the_incomplete_warning() {
    let dir = project();
    let root = dir.path();
    let config = r"[workspace]
vcs='none'
cache_dir='.cache'
include=['menu.toml','actions.toml']
[rules]
'identifiers/incomplete'='off'
[linters.identifiers.actions]
catalog={path='actions.toml',records='actions',field='name'}
references=[{path='menu.toml',records='buttons',field='tap'},{path='menu.toml',records='buttons',field='hold'}]
";
    fs::write(root.join("lintpile.toml"), config).unwrap();
    let actions = root.join("actions.toml");
    fs::write(&actions, "[[actions]]\nname='jump'\n").unwrap();
    let valid = "[[buttons]]\ntap='jump'\nhold='jump'\n";
    verify_recovery(
        root,
        "menu.toml",
        b"[[buttons]]\ntap='jupm'\nhold='jump'\n",
        &[Gap {
            bytes: b"[[buttons]]\ntap=true\nhold='jump'\n",
            counter: "partial_inventories",
            remaining: &[],
        }],
        |path| fs::write(path, valid).unwrap(),
        &["identifiers/unknown"],
    );
    let menu = root.join("menu.toml");
    fs::write(&menu, "[[buttons]]\ntap=true\nhold='jupm'\n").unwrap();
    let partial = scan(root, &["actions.toml"], 1);
    assert_eq!(
        partial["metrics"]["source_coverage"]["partial_inventories"],
        1
    );
    assert_eq!(partial["diagnostics"][0]["rule_id"], "identifiers/unknown");

    // A valid menu cannot compensate for an ambiguous catalog.
    fs::write(&menu, valid).unwrap();
    fs::write(&actions, "[[actions]]\nname='jump'\n".repeat(2)).unwrap();
    let ambiguous = scan(root, &["menu.toml"], 1);
    assert_eq!(
        ambiguous["metrics"]["source_coverage"]["partial_inventories"],
        1
    );
    assert_eq!(ambiguous["diagnostics"], serde_json::json!([]));

    fs::write(
        root.join("lintpile.toml"),
        config.replace("identifiers/incomplete", "identifiers/unknown"),
    )
    .unwrap();
    let validation = scan(root, &["--shadow"], 0);
    assert_eq!(
        validation["metrics"]["source_coverage"]["partial_inventories"],
        0
    );
    assert_eq!(
        validation["diagnostics"][0]["rule_id"],
        "identifiers/incomplete"
    );
}

#[cfg(feature = "arch")]
#[test]
fn unresolved_workspace_alias_is_not_a_repaired_boundary() {
    let dir = project();
    let root = dir.path();
    let policy = "[workspace]
vcs='none'
cache_dir='.cache'
include=['Cargo.toml','game/Cargo.toml']
[linters.arch]
check_circular_dependencies=false
[[linters.arch.boundaries]]
from='game'
forbid=['editor']
";
    fs::write(root.join("lintpile.toml"), policy).expect("write boundary policy");
    fs::create_dir(root.join("game")).unwrap();
    fs::write(
        root.join("game/Cargo.toml"),
        "[package]\nname='game'\n[dependencies]\napi.workspace=true\n",
    )
    .unwrap();
    verify_recovery(
        root,
        "Cargo.toml",
        b"[workspace.dependencies]\napi={package='editor',version='1'}\n",
        &[
            Gap {
                bytes: b"[workspace.dependencies]\nother={package='editor',version='1'}\n",
                counter: "partial_inventories",
                remaining: &[],
            },
            Gap {
                bytes: b"[package]\nname='unrelated'\n",
                counter: "partial_inventories",
                remaining: &[],
            },
        ],
        |owner| {
            fs::write(
                owner,
                "[workspace.dependencies]\napi={package='shared',version='1'}\n",
            )
            .expect("redirect alias to allowed package");
        },
        &["arch/forbidden-dependency"],
    );
}

#[cfg(feature = "unreal")]
#[test]
fn missing_import_row_is_not_a_redirector_repair() {
    use super::TestRepo;
    // UE4 summary, a single hashed name and a 28-byte import.
    let mut asset = 0x9e2a_83c1_u32.to_le_bytes().to_vec();
    for word in [
        -7_i32, 0, 515, 0, 0, 121, 0, 0, 1, 68, 0, 0, 0, 0, 1, 93, 17,
    ] {
        asset.extend(word.to_le_bytes());
    }
    asset.extend(b"ObjectRedirector\0");
    asset.extend([0; 4]);
    asset.resize(121, 0);
    let path = "Content/A.uasset";
    let repo = TestRepo::new(&[
        (path, &asset),
        (
            "lintpile.toml",
            b"[workspace]\ninclude=['**/*.uasset']\ncache_dir='.cache'\n",
        ),
    ]);
    let root = repo.root();
    repo.git(&["add", "."]);
    repo.commit_fixture("complete table");
    let save = ["--shadow", "--write-baseline", "saved.json"];
    let original = scan(root, &save, 0);
    assert_eq!(
        original["diagnostics"][0]["rule_id"],
        "unreal/uasset-object-redirector"
    );
    let saved = fs::read(root.join("saved.json")).unwrap();
    repo.write_files(&[(path, &asset[..120])]);
    for args in [&["--no-cache"][..], &[path], &[], &[]] {
        let gap = scan(root, args, 1);
        assert_eq!(gap["metrics"]["source_coverage"]["partial_inventories"], 1);
        assert_eq!(
            gap["input_gaps"],
            serde_json::json!([{"path":path,"code":"unreal/import-table/v1"}])
        );
        assert_eq!(gap["diagnostics"], serde_json::json!([]));
    }
    let report = |format| run_json(root, &["check", "--require-source", "--format", format], 1);
    let agent = report("agent");
    assert_eq!(agent["summary"]["status"], "incomplete");
    assert_eq!(agent["summary"]["input_gaps"][0]["path"], path);
    assert_eq!(
        report("sarif")["runs"][0]["properties"]["input_gaps"],
        agent["summary"]["input_gaps"]
    );
    run(
        root,
        &["check", "--shadow", "--write-baseline", "saved.json"],
        2,
    );
    assert_eq!(fs::read(root.join("saved.json")).unwrap(), saved);
    repo.git(&["add", path]);
    repo.write_files(&[(path, &asset)]);
    assert_eq!(scan(root, &["--staged"], 1)["input_gaps"][0]["path"], path);
    assert_eq!(scan(root, &save, 0)["diagnostics"], original["diagnostics"]);
    asset[60..64].fill(0);
    repo.write_files(&[(path, &asset)]);
    assert_eq!(scan(root, &save, 0)["diagnostics"], serde_json::json!([]));
}

#[cfg(feature = "unreal")]
#[test]
fn required_cook_list_distinguishes_empty_missing_bytes_and_valid_roots() {
    let dir = project();
    let root = dir.path();
    let name = "demo.unreal-required-packages.txt";
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\n[linters.files]\nenabled=false\n",
    )
    .unwrap();
    let probe = |bytes: &[u8], code| {
        fs::write(root.join(name), bytes).unwrap();
        scan(root, &[name], code)
    };
    for body in [b"".as_slice(), b"# no inputs\n", b"/Game/Missing.umap\n"] {
        let report = probe(body, 1);
        assert_eq!(
            report["diagnostics"][0]["rule_id"],
            "unreal/required-cook-list"
        );
    }
    let unavailable = probe(&[0xff], 1);
    assert_eq!(unavailable["metrics"]["source_coverage"]["invalid_utf8"], 1);
    assert_eq!(unavailable["diagnostics"], serde_json::json!([]));
    assert_eq!(
        probe(b"/Game/Maps/One # root\n", 0)["diagnostics"],
        serde_json::json!([])
    );
}

const UNITY_VERSION: &str = "ProjectSettings/ProjectVersion.txt";
const LEGACY: &[u8] = b"m_EditorVersion: 2019.4.0f1\n";
const CURRENT: &[u8] = b"m_EditorVersion: 2022.3.5f1\n";

fn unity_project() -> super::TestRepo {
    let gate = super::rule("legacy", "report($A)", "pass") + "  requires: { unity: '<2020.2' }\n";
    super::TestRepo::new(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['main.py']\ncache_dir='.cache'\n\
                          [policy]\nfail_on_categories=[]\n",
        ),
        ("main.py", b"report(1)\n"),
        ("rules/gate.yaml", gate.as_bytes()),
    ])
}

#[test]
fn unity_version_gap_is_not_a_repaired_script() {
    let repo = unity_project();
    let root = repo.root();
    // No descriptor is not a failed read.
    assert!(scan(root, &[], 0)["metrics"]["source_coverage"]["unresolved_targets"].is_null());
    let conflict = [CURRENT, LEGACY].concat();
    let invalid = [LEGACY, b"m_EditorVersion: invalid\n"].concat();
    verify_recovery(
        root,
        UNITY_VERSION,
        LEGACY,
        &[
            conflict.as_slice(),
            &[LEGACY, CURRENT].concat(),
            &invalid,
            b"\xff",
        ]
        .map(|bytes| Gap {
            bytes,
            counter: "unresolved_targets",
            remaining: &[],
        }),
        |input| fs::write(input, CURRENT).expect("resolve version"),
        &["test/legacy"],
    );
}

#[test]
fn unity_version_gap_follows_the_index_not_disk() {
    let repo = unity_project();
    let root = repo.root();
    repo.write_files(&[(UNITY_VERSION, CURRENT)]);
    repo.git(&["add", "."]);
    repo.commit_fixture("current");
    let conflict = [CURRENT, LEGACY].concat();
    repo.write_files(&[(UNITY_VERSION, &conflict), ("main.py", b"report(2)\n")]);
    repo.git(&["add", UNITY_VERSION, "main.py"]);
    repo.write_files(&[(UNITY_VERSION, CURRENT)]);
    let check = |code| {
        scan(root, &["--staged"], code)["metrics"]["source_coverage"]["unresolved_targets"].clone()
    };
    assert_eq!(check(1), 1);
    repo.git(&["add", UNITY_VERSION]);
    repo.write_files(&[(UNITY_VERSION, &conflict)]);
    assert!(check(0).is_null());
    assert_eq!(
        scan(root, &["main.py"], 1)["metrics"]["source_coverage"]["unresolved_targets"],
        1
    );
    let context = run_json(root, &["context"], 0);
    assert!(context["targets"]["unity"].is_null());
    assert!(context["project"]["warnings"].to_string().contains("Unity"));
    // The descriptor is still ambiguous, but this selection no longer needs it.
    repo.write_files(&[("lintpile.toml", b"[rules]\n\"test/legacy\"='off'\n")]);
    assert!(
        scan(root, &["main.py"], 0)["metrics"]["source_coverage"]["unresolved_targets"].is_null()
    );
}

#[cfg(feature = "arch")]
#[test]
fn unity_version_gap_follows_the_assembly_graph_not_just_selected_files() {
    let repo = unity_project();
    let root = repo.root();
    let policy = "[workspace]\nvcs='none'\ninclude=['Assets/**/*.asmdef']\n[[linters.arch.boundaries]]\nfrom='*'\nforbid=['Base']\n";
    let base = "Assets/Base.asmdef";
    let hidden = "Assets/Source~/A.asmdef";
    repo.write_files(&[
        ("lintpile.toml", policy.as_bytes()),
        (base, b"{\"name\":\"Base\"}\n"),
        (hidden, b"{\"name\":\"A\",\"references\":[\"Base\"]}\n"),
        (UNITY_VERSION, &[CURRENT, LEGACY].concat()),
    ]);
    for paths in [&[][..], &[base], &[hidden]] {
        let report = scan(root, paths, 1);
        assert_eq!(
            report["metrics"]["source_coverage"]["unresolved_targets"],
            1
        );
        // Selecting Base reaches the unchanged caller through its related location.
        let hit = &report["diagnostics"][0];
        assert_eq!(hit["rule_id"], "arch/forbidden-dependency");
        assert_eq!(
            Path::new(hit["location"]["path"].as_str().unwrap()),
            Path::new(hidden)
        );
        assert_eq!(
            Path::new(hit["related"][0]["location"]["path"].as_str().unwrap()),
            Path::new(base)
        );
    }
    repo.write_files(&[(
        "lintpile.toml",
        format!("{policy}[targets]\nUnity='2022.3.5f1'\n").as_bytes(),
    )]);
    let explicit = scan(root, &[], 0);
    assert!(explicit["metrics"]["source_coverage"]["unresolved_targets"].is_null());
    assert_eq!(explicit["diagnostics"], serde_json::json!([]));
    repo.write_files(&[("lintpile.toml", policy.as_bytes())]);
    fs::remove_file(root.join(hidden)).unwrap();
    let regular = scan(root, &[base], 0);
    assert!(regular["metrics"]["source_coverage"]["unresolved_targets"].is_null());
}

#[test]
fn unreal_descriptor_read_limit_is_not_a_version_downgrade() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ninclude=['Probe.hpp']\ncache_dir='.cache'\n",
    )
    .unwrap();
    fs::write(
        root.join("Probe.hpp"),
        "#include \"Engine.h\"\nusing namespace Studio;\n",
    )
    .unwrap();
    let mut descriptor = br#"{"EngineAssociation":"5.5"}"#.to_vec();
    descriptor.resize(1024 * 1024, b' ');
    let oversized = [descriptor.as_slice(), b" "].concat();
    verify_recovery(
        root,
        "Game.uproject",
        &descriptor,
        &[Gap {
            bytes: &oversized,
            counter: "unresolved_targets",
            remaining: &[],
        }],
        |file| fs::write(file, br#"{"EngineAssociation":"4.27"}"#).unwrap(),
        &[
            "unreal/cpp-include-engine-h",
            "unreal/cpp-using-namespace-header",
        ],
    );
}

#[test]
fn unreal_descriptor_set_must_be_unique_in_the_selected_snapshot() {
    let gate = super::rule("current", "report($A)", "pass") + "  requires: { unreal: '>=5' }\n";
    let policy = "[workspace]\nvcs='git'\ninclude=['main.py','readme.txt']\ncache_dir='.cache'\n[policy]\nfail_on_categories=[]\n";
    let repo = super::TestRepo::new(&[
        ("lintpile.toml", policy.as_bytes()),
        ("main.py", b"report(1)\n"),
        ("readme.txt", b"unrelated\n"),
        ("rules/current.yaml", gate.as_bytes()),
    ]);
    let root = repo.root();
    let selected = |code| scan(root, &["main.py"], code);
    assert!(selected(0)["metrics"]["source_coverage"]["unresolved_targets"].is_null());
    repo.write_files(&[("Game.uproject", br#"{"EngineAssociation":"5.5"}"#)]);
    repo.git(&["add", "."]);
    repo.commit_fixture("one descriptor");
    let baseline = root.join("accepted.json");
    let save = ["--shadow", "--write-baseline", "accepted.json"];
    let original = scan(root, &save, 0);
    assert_eq!(original["diagnostics"][0]["rule_id"], "test/current");
    let saved = fs::read(&baseline).unwrap();
    let other = "Editor.UPROJECT";
    repo.write_files(&[(other, br#"{"EngineAssociation":"4.27"}"#)]);
    selected(1);
    let missing = selected(1);
    assert_eq!(missing["metrics"]["cache_hits"], 1);
    assert_eq!(
        missing["metrics"]["source_coverage"]["unresolved_targets"],
        1
    );
    assert_eq!(missing["diagnostics"], serde_json::json!([]));
    scan(root, &["readme.txt"], 0);
    run(
        root,
        &["check", "--shadow", "--write-baseline", "accepted.json"],
        2,
    );
    assert_eq!(fs::read(&baseline).unwrap(), saved);
    repo.write_files(&[("main.py", b"report(2)\n")]);
    repo.git(&["add", "main.py", other]);
    fs::remove_file(root.join(other)).unwrap();
    let staged = scan(root, &["--staged"], 1);
    assert_eq!(
        staged["metrics"]["source_coverage"]["unresolved_targets"],
        1
    );
    assert_eq!(selected(1)["diagnostics"][0]["rule_id"], "test/current");
    repo.write_files(&[
        (other, b"{}"),
        (
            "lintpile.toml",
            format!("{policy}[targets]\nUnreal='4.27'\n").as_bytes(),
        ),
    ]);
    assert!(selected(0)["metrics"]["source_coverage"]["unresolved_targets"].is_null());
}
