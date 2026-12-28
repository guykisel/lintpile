//! Required file inputs and content-dependent encoding exemptions.
use super::tests::ctx_from;
use super::*;

#[test]
fn files_only_coverage_includes_cpp_headers() {
    let config = LintpileConfig::default();
    for path in ["a.h", "a.hh", "a.hpp", "a.hxx", "a.HXX"] {
        assert!(FilesLinter::new().expects_source(camino::Utf8Path::new(path), &config));
    }
    assert!(!FilesLinter::new().expects_source(camino::Utf8Path::new("a.uasset"), &config));
}

#[test]
fn executable_modules_still_require_source() {
    let config = LintpileConfig::default();
    for ext in ["mjs", "cjs", "mts", "cts", "MJS"] {
        let mut ctx = ctx_from(&format!("cook.{ext}"), b"const hp = 1;\n");
        ctx.metadata.is_executable = true;
        assert_eq!(
            FilesLinter.file_input(&ctx.rel_path, &config),
            FileInput::Text
        );
        assert_eq!(FilesLinter.check_file(&ctx, &config), Vec::new());
    }
}

#[test]
fn only_active_localization_checks_require_bytes() {
    let path = camino::Utf8Path::new("Content/Localization/Game/Game.archive");
    let mut config = LintpileConfig::default();
    for (bom, utf8, expected) in [
        (false, false, FileInput::Metadata),
        (true, false, FileInput::Bytes),
        (false, true, FileInput::Bytes),
        (true, true, FileInput::Bytes),
    ] {
        config.linters.files.forbid_bom = bom;
        config.linters.files.check_utf8 = utf8;
        assert_eq!(FilesLinter.file_input(path, &config), expected);
    }
    assert_eq!(
        FilesLinter.file_input(camino::Utf8Path::new("Other/Game.archive"), &config),
        FileInput::Metadata
    );
    for id in [RULE_NO_BOM, RULE_UTF8_ENCODING] {
        config
            .rules
            .insert(id.into(), lintpile_core::RuleSeverityOverride::Off);
    }
    assert_eq!(FilesLinter.file_input(path, &config), FileInput::Metadata);
    config.rules.clear();
    config.linters.files.enabled = false;
    assert_eq!(FilesLinter.file_input(path, &config), FileInput::Metadata);
}

#[test]
fn unreal_localization_encoding_is_format_specific() {
    let text = r#"{"FormatVersion":2,"Namespace":"","Subnamespaces":[{"Namespace":"🦊"}]}"#;
    let encode = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let bytes = encode(&format!("\u{feff}{text}"));
    let archive = "Content/Localization/Game/fr/Game.archive";
    let mut unpaired = bytes.clone();
    let surrogate = unpaired
        .windows(4)
        .position(|w| w == [0x3e, 0xd8, 0x8a, 0xdd])
        .unwrap();
    unpaired.drain(surrogate..surrogate + 2);
    let check = |path: &str, input: &[u8], config: &LintpileConfig| {
        let ctx = ctx_from(path, input);
        let diagnostics = FilesLinter::new().check_file(&ctx, config);
        assert!(diagnostics.iter().all(|d| d.fix.is_none()));
        diagnostics
            .into_iter()
            .map(|d| d.rule_id)
            .collect::<Vec<_>>()
    };
    let mut config = LintpileConfig::default();
    for path in [archive, "Plugins/P/Content/Localization/Game/Game.manifest"] {
        assert_eq!(check(path, &bytes, &config), Vec::<String>::new());
    }
    for (path, input) in [
        ("src/a.cpp", bytes.as_slice()),
        ("Other/Game.archive", &bytes),
        (archive, &unpaired),
        (archive, &bytes[..bytes.len() - 1]),
        (archive, &bytes[..bytes.len() - 2]),
        (archive, &encode("\u{feff}{}")),
    ] {
        assert_eq!(
            check(path, input, &config),
            [RULE_NO_BOM, RULE_UTF8_ENCODING]
        );
    }
    config.rules.insert(
        RULE_UTF8_ENCODING.into(),
        lintpile_core::RuleSeverityOverride::Error,
    );
    assert_eq!(check(archive, &bytes, &config), [RULE_UTF8_ENCODING]);
}
