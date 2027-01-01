use lintpile_core::{LineCol, LintpileConfig, Span};
use lintpile_resolution::resolution::Resolution;
use lintpile_test_support::workspace;
use lintpile_unity::{
    references::unity_script,
    unity_scripts::{MembershipError, PlayerScripts},
};
use serde_json::json;

const GUID: &str = "abababababababababababababababab";
const PLAYER: &str = "Assets/Player.cs";
const MOVED: &str = "Assets/Runtime/Player.cs";
const META: &str = "Assets/Player.cs.meta";
const OTHER: &str = "Assets/Runtime/Player.cs.meta";

fn export(files: &[&str]) -> String {
    json!({"target":"StandaloneWindows64","selection":"PlayerWithoutTestAssemblies","complete":true,"sourceFiles":files}).to_string()
}

fn meta() -> Vec<u8> {
    format!("fileFormatVersion: 2\r\nguid: {GUID}\r\nMonoImporter:\r\n  externalObjects: {{}}\r\n")
        .into_bytes()
}

#[test]
fn removal_is_not_omission_even_with_the_same_checkout() {
    let config = LintpileConfig::default();
    let ws = workspace([
        (PLAYER, vec![]),
        (META, meta()),
        (MOVED, vec![]),
        (OTHER, meta()),
    ]);
    let script = PlayerScripts::from_export(&export(&[PLAYER])).unwrap();
    let empty = PlayerScripts::from_export(&export(&[])).unwrap();
    let both = PlayerScripts::from_export(&export(&[PLAYER, MOVED])).unwrap();
    let moved = PlayerScripts::from_export(&export(&[MOVED])).unwrap();
    assert_eq!(both.active().len(), 2);
    assert_eq!(
        unity_script(&empty.index(&ws, &config), 11_500_000, GUID, 3),
        Resolution::Missing
    );
    let index = both.index(&ws, &config);
    let Resolution::Ambiguous {
        matches,
        unexamined,
    } = unity_script(&index, 11_500_000, GUID, 3)
    else {
        panic!("duplicate")
    };
    assert!(unexamined.is_empty());
    assert_eq!(matches.len(), 2);
    for (target, source, sidecar) in [(&script, PLAYER, META), (&moved, MOVED, OTHER)] {
        let index = target.index(&ws, &config);
        let result = unity_script(&index, 11_500_000, GUID, 3);
        assert_eq!(result, unity_script(&index, 11_500_000, GUID, 3));
        let Resolution::Unique(hit) = result else {
            panic!("active only")
        };
        assert_eq!(hit.provider.as_str(), source);
        assert_eq!(hit.sites.len(), 1);
        assert_eq!(hit.sites[0].path, sidecar);
        assert_eq!(hit.sites[0].span, Some(Span::new(28, 60)));
        assert_eq!(hit.sites[0].line_col, Some(LineCol { line: 2, column: 7 }));
    }
    // Unity reimported the moved script with a fresh ID. The old sidecar
    // can still be visible, but it no longer belongs to an active provider.
    let fresh = format!("fileFormatVersion: 2\nguid: {}", "cd".repeat(16));
    let detached = workspace([(META, meta()), (MOVED, vec![]), (OTHER, fresh.into_bytes())]);
    assert_eq!(
        unity_script(&moved.index(&detached, &config), 11_500_000, GUID, 3),
        Resolution::Missing
    );
    let missing = workspace([(PLAYER, vec![]), (META, meta()), (MOVED, vec![])]);
    let sparse = both.index(&missing, &config);
    let Resolution::Incomplete {
        visible: Some(hit),
        unexamined,
    } = unity_script(&sparse, 11_500_000, GUID, 3)
    else {
        panic!("one unexamined")
    };
    assert_eq!(hit.provider.as_str(), PLAYER);
    assert_eq!(unexamined.iter().next().unwrap().as_str(), MOVED);
    assert!(matches!(
        unity_script(&moved.index(&missing, &config), 11_500_000, GUID, 3),
        Resolution::Incomplete { visible: None, .. }
    ));
    assert!(matches!(
        unity_script(&moved.index(&ws, &config), 11_500_000, GUID, 3),
        Resolution::Unique(_)
    ));
}

#[test]
fn reject_unsupported_inventory_instead_of_dropping_members() {
    use MembershipError::{
        DuplicateSource, MalformedExport, Package, PartialExport, UnsupportedPath,
        UnsupportedTarget,
    };
    let valid = export(&[PLAYER]);
    for (raw, expected) in [
        ("{}".to_owned(), MalformedExport),
        (valid.replace("true", "false"), PartialExport),
        (
            valid.replace("StandaloneWindows64", "Android"),
            UnsupportedTarget,
        ),
        (
            valid.replace("PlayerWithoutTestAssemblies", "Editor"),
            UnsupportedTarget,
        ),
        (export(&[PLAYER, PLAYER]), DuplicateSource),
        (export(&[PLAYER, "Packages/studio/X.cs"]), Package),
    ] {
        assert_eq!(PlayerScripts::from_export(&raw).unwrap_err(), expected);
    }
    for path in [
        "Assets/../X.cs",
        "Assets//X.cs",
        "Assets\\X.cs",
        "Assets/Resources~/X.cs",
        "Assets/X.cs.meta",
        "C:/Assets/X.cs",
    ] {
        assert_eq!(
            PlayerScripts::from_export(&export(&[PLAYER, path])).unwrap_err(),
            UnsupportedPath
        );
    }
}

#[test]
fn minimal_sidecar_preserves_a_real_reference_and_its_declaration() {
    // Header-only script metadata emitted by Unity 6000.7; no final newline.
    let sidecar = format!("fileFormatVersion: 2\nguid: {GUID}");
    let reference = format!("  m_Script: {{fileID: 11500000, guid: {GUID}, type: 3}}");
    let use_file = lintpile_core::FileContext::from_bytes(
        "Assets/Unit.prefab".into(),
        "Assets/Unit.prefab".into(),
        reference.into_bytes(),
    );
    let token = use_file
        .source()
        .unwrap()
        .find("guid: ")
        .unwrap()
        .span()
        .end;
    let usage = use_file.source().unwrap().get(token..token + 32).unwrap();
    let site = use_file.location(usage.span());
    let ws = workspace([(PLAYER, vec![]), (META, sidecar.as_bytes().to_vec())]);
    let target = PlayerScripts::from_export(&export(&[PLAYER])).unwrap();
    let index = target.index(&ws, &LintpileConfig::default());
    let Resolution::Unique(hit) = unity_script(&index, 11_500_000, usage.text(), 3) else {
        panic!("minimal header")
    };
    assert_eq!(site.path, "Assets/Unit.prefab");
    assert_eq!(use_file.snippet(site.span.unwrap()), Some(GUID));
    let span = hit.sites[0].span.unwrap();
    assert_eq!(&sidecar[span.start..span.end], GUID);
    assert_eq!(hit.sites[0].path, META);
}

#[test]
fn uninspected_never_means_absent() {
    let target = PlayerScripts::from_export(&export(&[PLAYER])).unwrap();
    let config = LintpileConfig::default();
    let mut bad = meta();
    bad.extend_from_slice(format!("guid: {GUID}").as_bytes());
    let mut stale = workspace([(PLAYER, vec![]), (META, meta())]);
    stale.files[1].size -= 1;
    let mut duplicate = workspace([(PLAYER, vec![]), (META, meta())]);
    duplicate.files.push(duplicate.files[1].clone());
    let mut link = workspace([(PLAYER, vec![]), (META, meta())]);
    link.files[0].metadata.is_symlink = true;
    for ws in [
        workspace([(META, meta())]),
        workspace([(PLAYER, vec![]), (META, bad)]),
        workspace([
            (PLAYER, vec![]),
            (META, b"fileFormatVersion: 2\nguid: bad".to_vec()),
        ]),
        stale,
        duplicate,
        link,
    ] {
        let index = target.index(&ws, &config);
        assert!(matches!(
            unity_script(&index, 11_500_000, GUID, 3),
            Resolution::Incomplete { visible: None, .. }
        ));
    }
    let mut limited = config;
    limited.workspace.max_text_read_bytes = meta().len() as u64 - 1;
    let ws = workspace([(PLAYER, vec![]), (META, meta())]);
    assert!(matches!(
        unity_script(&target.index(&ws, &limited), 11_500_000, GUID, 3),
        Resolution::Incomplete { visible: None, .. }
    ));
}
