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
fn shader_source_requires_text_without_new_executable_advice() {
    let mut config = LintpileConfig::default();
    config.linters.files.check_unexpected_executable = true;
    for ext in ["hLsL", "USH", "usf", "shader"] {
        let mut ctx = ctx_from(&format!("Glow.{ext}"), b"// clean\n");
        ctx.metadata.is_executable = true;
        assert_eq!(
            FilesLinter.file_input(&ctx.rel_path, &config),
            FileInput::Text
        );
        assert_eq!(FilesLinter.check_file(&ctx, &config), Vec::new());
    }
    for path in ["Glow.spv", "Glow.dxil", "Glow.hlsl.bin", "Glow.png"] {
        assert_eq!(
            FilesLinter.file_input(camino::Utf8Path::new(path), &config),
            FileInput::Metadata
        );
    }
    config.linters.files.enabled = false;
    assert_eq!(
        FilesLinter.file_input(camino::Utf8Path::new("Glow.hlsl"), &config),
        FileInput::Metadata
    );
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

#[test]
fn encoding_switches_select_their_own_callback_and_share_the_byte_requirement() {
    let ctx = ctx_from("Content/Localization/Game/Game.archive", b"\xff\xfe{\0}\0");
    let mut config = LintpileConfig::default();
    config.linters.files.max_file_size_bytes = Some(5);
    for (bom, utf8, expected) in [
        (true, false, "files/no-bom"),
        (false, true, "files/utf8-encoding"),
    ] {
        config.linters.files.forbid_bom = bom;
        config.linters.files.check_utf8 = utf8;
        assert_eq!(
            FilesLinter.file_input(&ctx.rel_path, &config),
            FileInput::Bytes
        );
        let hits = FilesLinter.check_file(&ctx, &config);
        assert_eq!(
            hits.iter()
                .map(|hit| hit.rule_id.as_str())
                .collect::<Vec<_>>(),
            ["files/max-file-size", expected]
        );
        assert_eq!(hits[0].severity, Severity::Warning);
        assert_eq!(hits[1].severity, Severity::Error);
        assert!(hits.iter().all(|hit| hit.fix.is_none()));
        config
            .rules
            .insert(expected.into(), lintpile_core::RuleSeverityOverride::Off);
        assert_eq!(
            FilesLinter.file_input(&ctx.rel_path, &config),
            FileInput::Metadata
        );
        config.rules.clear();
    }
}

#[test]
fn size_limit_uses_metadata_when_bytes_are_unavailable() {
    let mut ctx = ctx_from("Map.uasset", b"");
    ctx.metadata.size = 10;
    ctx.is_binary = true;
    let mut config = LintpileConfig::default();
    for limit in [None, Some(10), Some(11)] {
        config.linters.files.max_file_size_bytes = limit;
        assert_eq!(FilesLinter.check_file(&ctx, &config), Vec::new());
    }
    config.linters.files.max_file_size_bytes = Some(9);
    assert_eq!(
        FilesLinter.file_input(&ctx.rel_path, &config),
        FileInput::Metadata
    );
    let hits = FilesLinter.check_file(&ctx, &config);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rule_id, "files/max-file-size");
    assert_eq!(
        hits[0].message,
        "file size (10 bytes) exceeds configured limit (9 bytes)"
    );
}

#[test]
fn localization_requires_one_unambiguous_envelope_branch() {
    let config = LintpileConfig::default();
    let check = |members: &str| {
        let text = format!("\u{feff}{{{members}}}");
        let bytes: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let ctx = ctx_from("Content/Localization/Game/fr/Game.archive", &bytes);
        FilesLinter
            .check_file(&ctx, &config)
            .into_iter()
            .map(|d| d.rule_id)
            .collect::<Vec<_>>()
    };
    let envelope = |tail: &str| check(&format!(r#""FormatVersion":1,"Namespace":"",{tail}"#));
    for tail in [
        r#""Children":[],"Children":false"#,
        r#""Children":false,"Children":[]"#,
        r#""Children":[],"Chil\u0064ren":[]"#,
        r#""Children":[],"FormatVersion":1"#,
        r#""Namespace":"other","Subnamespaces":[]"#,
        r#""Subnamespaces":[],"Subnamespaces":[]"#,
        r#""Children":[],"unused":}"#,
    ] {
        assert_eq!(envelope(tail), [RULE_NO_BOM, RULE_UTF8_ENCODING], "{tail}");
    }
    for tail in [
        r#""Children":[],"unused":1,"unused":2"#,
        r#""Subnamespaces":[{"Namespace":"x","Children":false}]"#,
        r#""Children":[],"Children":false,"Subnamespaces":[]"#,
        r#""Subnamespaces":false,"Subnamespaces":[],"Children":[]"#,
    ] {
        assert!(envelope(tail).is_empty(), "{tail}");
    }
}

#[test]
fn discovered_checks_share_text_but_not_switches_or_reporting_identity() {
    let text = "\u{202e}\n<<<<<<< HEAD\n";
    let ctx = ctx_from("main.rs", text.as_bytes());
    let rules = FilesLinter.rules();
    for id in ["files/no-bidi-trojan-source", "files/no-merge-conflicts"] {
        assert_eq!(rules.iter().filter(|rule| rule.id == id).count(), 1);
    }
    for (bidi, conflicts) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut cfg = LintpileConfig::default();
        cfg.linters.files.forbid_bidi_trojan_source = bidi;
        cfg.linters.files.forbid_merge_conflicts = conflicts;
        let hits = FilesLinter.check_file(&ctx, &cfg);
        let actual: Vec<_> = hits
            .iter()
            .map(|hit| (hit.rule_id.as_str(), hit.location.span))
            .collect();
        let mut expected = Vec::new();
        if bidi {
            expected.push(("files/no-bidi-trojan-source", Some(Span::new(0, 3))));
        }
        if conflicts {
            expected.push(("files/no-merge-conflicts", Some(Span::new(4, 16))));
        }
        assert_eq!(actual, expected);
    }
}

#[test]
fn signatures_change_encoding_advice_not_readability_or_finding_eligibility() {
    let cfg = LintpileConfig::default();
    for (bytes, evidence) in [
        (&b"fLaC\xff"[..], "audio/x-flac"),
        (b"\xff\xd8\xff\xe1", "JPEG"),
        (b"\xc1\x83\x2a\x9e", "Unreal package"),
        (b"\xffbad", "detected encoding"),
    ] {
        let ctx = ctx_from("payload.txt", bytes);
        let hits = FilesLinter.check_file(&ctx, &cfg);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].rule_id, RULE_UTF8_ENCODING);
        assert!(hits[0].message.contains(evidence), "{hits:?}");
        assert!(hits[0].fix.is_none());
    }
    let text = ctx_from("payload.txt", b"fLaC can occur in source.\n");
    assert!(text.format_hint().is_ok());
    assert_eq!(FilesLinter.check_file(&text, &cfg), Vec::new());
}
