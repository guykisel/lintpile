mod registry;
mod structured;

use lintpile_core::UnrealLinterConfig;
use lintpile_test_support::workspace;
use proptest::prelude::*;

use super::*;

/// Synthesizes a valid minimal UE5 `FPackageFileSummary` + `NameMap` for unit testing.
fn build_synthetic_ue5_uasset(
    package_name: &str,
    names: &[&str],
    imports: &[(i32, i32)],
) -> Vec<u8> {
    build_asset(package_name, names, imports, 522, 1008, 40)
}

// Fixtures pin row widths independently of the reader's version gates.
fn build_asset(
    package_name: &str,
    names: &[&str],
    imports: &[(i32, i32)],
    ue4: i32,
    ue5: i32,
    width: usize,
) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&PACKAGE_FILE_TAG_LE.to_le_bytes());
    let legacy: i32 = if ue5 == 0 { -7 } else { -8 };
    for value in [legacy, 0, ue4] {
        buf.extend_from_slice(&value.to_le_bytes());
    }
    if ue5 != 0 {
        buf.extend_from_slice(&ue5.to_le_bytes());
    }
    buf.extend_from_slice(&[0; 4]); // Licensee
    if ue5 >= 1016 {
        buf.extend_from_slice(&[0xff; 20]); // SavedHash
    } else {
        buf.extend_from_slice(&[0; 4]); // Custom version count
    }

    let total_header_size_pos = buf.len();
    buf.extend_from_slice(&0i32.to_le_bytes()); // TotalHeaderSize placeholder

    if ue5 >= 1016 {
        buf.extend_from_slice(&[0; 4]); // Custom version count
    }
    write_fstring(&mut buf, package_name);
    buf.extend_from_slice(&0u32.to_le_bytes()); // PackageFlags

    buf.extend_from_slice(&i32::try_from(names.len()).unwrap().to_le_bytes()); // NameCount
    let name_offset_pos = buf.len();
    buf.extend_from_slice(&0i32.to_le_bytes()); // NameOffset placeholder

    if ue5 >= 1008 {
        buf.extend_from_slice(&[0; 8]); // SoftObjectPathsCount/Offset
    }
    // LocalizationId (UE4 >= 516)
    write_fstring(&mut buf, "");
    // GatherableTextDataCount/Offset (UE4 >= 459)
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    // ExportCount/ExportOffset
    buf.extend_from_slice(&1i32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    // ImportCount/ImportOffset
    buf.extend_from_slice(&i32::try_from(imports.len()).unwrap().to_le_bytes());
    let import_offset_pos = buf.len();
    buf.extend_from_slice(&0i32.to_le_bytes());

    let name_offset = i32::try_from(buf.len()).unwrap();
    buf[name_offset_pos..name_offset_pos + 4].copy_from_slice(&name_offset.to_le_bytes());

    for name in names {
        write_fstring(&mut buf, name);
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
    }

    let import_offset = i32::try_from(buf.len()).unwrap();
    buf[import_offset_pos..import_offset_pos + 4].copy_from_slice(&import_offset.to_le_bytes());
    for &(class, object) in imports {
        let fields = [-1, 0, class, 0, 0, object, 0, 0, 0, 0];
        for field in &fields[..width / 4] {
            buf.extend_from_slice(&field.to_le_bytes());
        }
    }
    let total_size = i32::try_from(buf.len()).unwrap();
    buf[total_header_size_pos..total_header_size_pos + 4]
        .copy_from_slice(&total_size.to_le_bytes());
    buf
}

fn write_fstring(buf: &mut Vec<u8>, s: &str) {
    if s.is_empty() {
        buf.extend_from_slice(&0i32.to_le_bytes());
        return;
    }
    let len = i32::try_from(s.len() + 1).unwrap();
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
}

#[test]
fn swapped_ue4_summary_preserves_field_errors_and_byte_order() {
    // Encode independently of binrw and omit the UE5 word.
    let mut bytes = PACKAGE_FILE_TAG_LE.to_be_bytes().to_vec();
    bytes.extend_from_slice(&(-7_i32).to_be_bytes());
    bytes.extend_from_slice(&864_i32.to_be_bytes());
    bytes.extend_from_slice(&522_i32.to_be_bytes());
    assert_eq!(
        parse_uasset_header(&bytes).unwrap_err(),
        HeaderParseError::Truncated("FileVersionLicenseeUE4")
    );
    bytes.extend_from_slice(&0_i32.to_be_bytes()); // Licensee
    bytes.extend_from_slice(&0_i32.to_be_bytes()); // Custom version count
    bytes.extend_from_slice(&128_i32.to_be_bytes());
    bytes.extend_from_slice(&(-2_i32).to_be_bytes()); // UTF-16 with terminator
    bytes.extend_from_slice(&[0, b'A', 0, 0]);
    bytes.resize(128, 0);
    let header = parse_uasset_header(&bytes).unwrap();
    assert_eq!(header.file_version_ue4, 522);
    assert_eq!(header.file_version_ue5, 0);
    assert_eq!(header.total_header_size, 128);
    assert_eq!(header.package_name, "A");
}

#[derive(binrw::BinWrite)]
struct VersionFixture {
    tag: u32,
    legacy: i32,
    ue3: i32,
    ue4: i32,
    ue5: i32,
    licensee: i32,
}

#[test]
fn saved_hash_precedes_header_size_and_custom_versions() {
    use binrw::BinWrite;
    use Layout::{Legacy, SavedHash};
    #[derive(Clone, Copy)]
    enum Layout {
        Legacy,
        SavedHash,
    }

    // Pin wire values independently of the parser's thresholds.
    for (ue5, layout) in [(1015, Legacy), (1016, SavedHash), (1018, SavedHash)] {
        let mut output = Cursor::new(Vec::new());
        VersionFixture {
            tag: PACKAGE_FILE_TAG_LE,
            legacy: -9,
            ue3: 864,
            ue4: 522,
            ue5,
            licensee: 0,
        }
        .write_le(&mut output)
        .unwrap();
        let mut bytes = output.into_inner();
        let size = 512_i32.to_le_bytes();
        if matches!(layout, SavedHash) {
            bytes.extend_from_slice(&[0xff; 20]);
            assert_eq!(
                parse_uasset_header(&bytes[..bytes.len() - 1]).unwrap_err(),
                HeaderParseError::Truncated("SavedHash")
            );
            bytes.extend_from_slice(&size);
        }
        bytes.extend_from_slice(&1_i32.to_le_bytes());
        bytes.extend_from_slice(&[0xab; 20]);
        if matches!(layout, Legacy) {
            bytes.extend_from_slice(&size);
        }
        write_fstring(&mut bytes, "/Game/Maps/Sample");
        bytes.resize(512, 0);
        let header = parse_uasset_header(&bytes).unwrap();
        assert_eq!(header.total_header_size, 512);
        assert_eq!(header.package_name, "/Game/Maps/Sample");
    }
}

#[test]
fn import_tail_is_not_the_next_row() {
    for (ue4, ue5, width) in [(519, 0, 28), (520, 0, 36), (522, 1002, 36), (522, 1003, 40)] {
        let raw = build_asset(
            "/Game/A",
            &["/Game/Decoy", "Class", "ObjectRedirector", "/Game/Real"],
            &[(1, 1), (2, 3)],
            ue4,
            ue5,
            width,
        );
        let header = parse_uasset_header(&raw).unwrap();
        assert_eq!(
            header.imported_packages,
            BTreeSet::from(["/Game/Real".into()])
        );
        assert!(header.import_table_complete && header.has_object_redirector);
        let short = parse_uasset_header(&raw[..raw.len() - 1]).unwrap();
        assert!(!short.import_table_complete && short.imported_packages.is_empty());
    }
}

#[test]
fn later_summary_fields_do_not_imply_a_known_import_width() {
    for (ue5, known) in [(1018, true), (1019, false)] {
        let bytes = build_asset(
            "/Game/A",
            &["ObjectRedirector", "/Game/B"],
            &[(0, 1)],
            522,
            ue5,
            40,
        );
        let header = parse_uasset_header(&bytes).unwrap();
        assert_eq!(header.file_version_ue5, ue5);
        assert_eq!(header.import_count, 1);
        assert_eq!(header.import_table_complete, known);
        assert_eq!(header.has_object_redirector, known);
        assert_eq!(header.imported_packages.contains("/Game/B"), known);
    }
}

#[test]
fn only_filter_editor_only_omits_the_localization_id() {
    for (flags, localized) in [
        (0_u32, true),
        (0x40, true),
        (0x8000_0000, false),
        (0x8000_0040, false),
    ] {
        // UE4 summary without a UE5 version word. Pin a nonzero export count after the optional string.
        let mut bytes = PACKAGE_FILE_TAG_LE.to_le_bytes().to_vec();
        for word in [-7_i32, 0, 522, 0, 0, 512] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        write_fstring(&mut bytes, "/Game/A");
        bytes.extend_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        if localized {
            write_fstring(&mut bytes, "en");
        }
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&7_i32.to_le_bytes());
        bytes.extend_from_slice(&[0; 12]);
        let header = parse_uasset_header(&bytes).unwrap();
        assert_eq!(header.package_flags, flags);
        assert_eq!(header.file_version_ue5, 0);
        assert_eq!(header.export_count, 7);
        assert!(header.import_table_complete);
    }
}

#[test]
fn incomplete_imports_do_not_publish_a_partial_graph() {
    let mut raw =
        build_synthetic_ue5_uasset("/Game/A", &["ObjectRedirector", "/Game/B"], &[(0, 1); 2]);
    let full = parse_uasset_header(&raw).unwrap();
    assert!(full.import_table_complete && full.has_object_redirector);
    let check = |bytes: &[u8]| {
        let header = parse_uasset_header(bytes).unwrap();
        assert!(!header.import_table_complete);
        assert!(!header.has_object_redirector);
        assert!(header.imported_packages.is_empty());
    };
    check(&raw[..raw.len() - 1]);
    raw[12..16].copy_from_slice(&523_i32.to_le_bytes());
    check(&raw);
}

#[test]
fn unused_names_are_neither_imports_nor_redirectors() {
    let raw = build_synthetic_ue5_uasset(
        "/Game/A",
        &["/Game/B", "/Script/UnrealEd", "ObjectRedirector"],
        &[],
    );
    let header = parse_uasset_header(&raw).unwrap();
    assert!(header.imported_packages.is_empty());
    assert!(!header.has_object_redirector);
}

#[test]
fn parses_ue5_uasset_and_detects_redirector_editor_ref_and_cycle() {
    let asset_a = build_synthetic_ue5_uasset(
        "/Game/Characters/BP_Hero",
        &[
            "/Game/Characters/BP_Hero",
            "/Game/Weapons/BP_Rifle",
            "/Script/UnrealEd",
            "ObjectRedirector",
        ],
        &[(3, 1), (-1, 2)],
    );
    let asset_b = build_synthetic_ue5_uasset(
        "/Game/Weapons/BP_Rifle",
        &["/Game/Weapons/BP_Rifle", "/Game/Characters/BP_Hero"],
        &[(-1, 1)],
    );
    let corrupt = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00];

    let ws = workspace([
        ("Content/Characters/BP_Hero.uasset", asset_a),
        ("Content/Weapons/BP_Rifle.uasset", asset_b),
        ("Content/Broken.uasset", corrupt),
    ]);
    let diags = check_uasset_workspace(&ws, &UnrealLinterConfig::default());
    let ids: Vec<&str> = diags.iter().map(|d| d.rule_id.as_str()).collect();
    assert!(ids.contains(&RULE_UASSET_OBJECT_REDIRECTOR), "ids={ids:?}");
    assert!(!ids.contains(&RULE_UASSET_EDITOR_ONLY_REF), "ids={ids:?}");
    assert!(ids.contains(&RULE_UASSET_CIRCULAR_REF), "ids={ids:?}");
    assert!(ids.contains(&RULE_UASSET_INVALID_HEADER), "ids={ids:?}");

    let mut config = LintpileConfig::default();
    config.linters.unreal.report_editor_imports = true;
    let opted_in = check_uasset_workspace(&ws, &config.linters.unreal);
    let pass = Box::new(PackagePass::new(&config));
    for file in &ws.files {
        pass.observe(&file.rel_path, &ws.fs.read_bytes(&file.rel_path).unwrap());
    }
    assert_eq!(pass.finish(&ws).diagnostics, opted_in);
    let mut candidates = opted_in
        .iter()
        .filter(|d| d.rule_id == RULE_UASSET_EDITOR_ONLY_REF);
    let candidate = candidates.next().unwrap();
    assert!(candidates.next().is_none());
    assert_eq!(candidate.severity, Severity::Hint);
    assert_eq!(candidate.confidence, Confidence::Low);
    assert!(candidate
        .message
        .ends_with("imports editor-like package(s): /Script/UnrealEd"));
    assert_eq!(opted_in.len(), diags.len() + 1);
}

#[test]
fn observed_packages_and_bounded_workspace_reads_build_one_graph() {
    use lintpile_core::{Linter, LintpileConfig};

    let a = "Content/A.uasset";
    let b = "Content/B.umap";
    let to_b = build_synthetic_ue5_uasset("/Game/A", &["/Game/A", "/Game/B"], &[(-1, 1)]);
    let to_a = build_synthetic_ue5_uasset("/Game/B", &["/Game/B", "/Game/A"], &[(-1, 1)]);
    let mut cfg = LintpileConfig::default();
    let linter = crate::UnrealLinter;
    // A contradictory reread would lose the cycle and the invalid-header finding.
    let ctx = workspace([(a, vec![]), (b, to_a.clone()), ("empty.umap", to_b.clone())]);
    let pass = linter.workspace_pass(&cfg).unwrap();
    pass.observe(Utf8Path::new(a), &to_b);
    pass.observe(Utf8Path::new("empty.umap"), &[]);
    let results = pass.finish(&ctx);
    let hits: Vec<_> = results
        .diagnostics
        .iter()
        .map(|d| (d.rule_id.as_str(), d.location.path.as_str()))
        .collect();
    assert_eq!(
        hits,
        [
            (RULE_UASSET_INVALID_HEADER, "empty.umap"),
            (RULE_UASSET_CIRCULAR_REF, a)
        ]
    );

    // The same short cap applies to loaded A and independently read B.
    cfg.linters.unreal.uasset_max_header_read_bytes = 3;
    let ctx = workspace([(a, to_b.clone()), (b, to_a)]);
    let pass = linter.workspace_pass(&cfg).unwrap();
    pass.observe(Utf8Path::new(a), &to_b);
    let hits = pass.finish(&ctx).diagnostics;
    assert_eq!(hits.len(), 2);
    assert!(hits
        .iter()
        .all(|d| d.rule_id == RULE_UASSET_INVALID_HEADER
            && d.message.contains("shorter than 4-byte")));
    cfg.linters.unreal.check_uasset = false;
    assert!(linter.workspace_pass(&cfg).is_none());
    cfg.linters.unreal.check_uasset = true;
    cfg.linters.unreal.enabled = false;
    assert!(linter.workspace_pass(&cfg).is_none());
}

#[test]
fn importing_the_redirector_class_is_not_a_redirector_instance() {
    let raw = build_synthetic_ue5_uasset("/Game/A", &["Class", "ObjectRedirector"], &[(0, 1)]);
    let header = parse_uasset_header(&raw).unwrap();
    assert!(header.import_table_complete);
    assert!(!header.has_object_redirector);
}

proptest! {
    #[test]
    fn uasset_header_parser_never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = parse_uasset_header(&bytes);
    }
}

#[test]
fn import_evidence_depends_on_the_table_and_its_consumers() {
    use lintpile_core::{Inventory, Linter, LintpileConfig, RuleSeverityOverride};
    let a = "Content/A.uasset";
    let b = "Content/B.umap";
    let row = |version| {
        build_asset(
            "/Game/A",
            &["ObjectRedirector", "/Game/B"],
            &[(0, 1)],
            522,
            version,
            40,
        )
    };
    let mut cfg = LintpileConfig::default();
    let mut raw = row(1008);
    let end = raw.len();
    raw.push(0);
    for cap in [end - 1, end, end + 1] {
        cfg.linters.unreal.uasset_max_header_read_bytes = cap;
        let pass = crate::UnrealLinter.workspace_pass(&cfg).unwrap();
        pass.observe(Utf8Path::new(a), &raw);
        let out = pass.finish(&workspace([(a, raw.clone())]));
        assert_eq!(out.inventory == Inventory::Complete, cap >= end);
        assert_eq!(out.diagnostics.len(), usize::from(cap >= end));
    }
    cfg = LintpileConfig::default();
    let positive =
        build_synthetic_ue5_uasset("/Game/B", &["ObjectRedirector", "/Game/A"], &[(0, 1)]);
    let empty = build_synthetic_ue5_uasset("/Game/A", &[], &[]);
    for (bytes, expected) in [
        (empty, Inventory::Complete),
        (row(1019), Inventory::Partial),
        (raw[..end - 1].to_vec(), Inventory::Partial),
    ] {
        let ctx = workspace([(a, bytes), (b, positive.clone())]);
        let out = crate::UnrealLinter.analyze_workspace(&ctx, &cfg);
        assert_eq!(out.inventory, expected);
        assert_eq!(out.diagnostics.len(), 1);
        assert_eq!(out.diagnostics[0].rule_id, RULE_UASSET_OBJECT_REDIRECTOR);
        assert_eq!(out.diagnostics[0].location.path, b);
    }
    cfg.linters.unreal.forbid_object_redirectors = false;
    cfg.rules.insert(
        RULE_UASSET_EXCESSIVE_HARD_REFS.into(),
        RuleSeverityOverride::Off,
    );
    let check = |path, config: &LintpileConfig| {
        crate::UnrealLinter
            .analyze_workspace(&workspace([(path, row(1019))]), config)
            .inventory
    };
    assert_eq!(check("Other.umap", &cfg), Inventory::Complete);
    assert_eq!(check(a, &cfg), Inventory::Partial);
    cfg.rules
        .insert(RULE_UASSET_CIRCULAR_REF.into(), RuleSeverityOverride::Off);
    assert_eq!(check(a, &cfg), Inventory::Complete);
    cfg.linters.unreal.report_editor_imports = true;
    assert_eq!(check(a, &cfg), Inventory::Partial);
}

#[test]
fn header_cycle_follows_imports_not_sorted_members() {
    let asset = |from, to| build_synthetic_ue5_uasset(from, &[from, to], &[(-1, 1)]);
    let mut files = [
        ("Content/A.uasset", asset("/Game/A", "/Game/C")),
        ("Content/B.umap", asset("/Game/B", "/Game/A")),
        ("Content/C.uasset", asset("/Game/C", "/Game/B")),
    ];
    let check = |files| check_uasset_workspace(&workspace(files), &UnrealLinterConfig::default());
    let hits = check(files.clone());
    let [hit] = hits.as_slice() else {
        panic!("expected one import cycle")
    };
    assert_eq!(hit.rule_id, RULE_UASSET_CIRCULAR_REF);
    assert_eq!(hit.location.path, "Content/A.uasset");
    assert_eq!(hit.confidence, Confidence::High);
    assert_eq!(hit.severity, Severity::Error);
    assert_eq!(
        hit.message,
        "Package header import cycle: /Game/A -> /Game/C -> /Game/B -> /Game/A"
    );
    files.reverse();
    assert_eq!(check(files.clone()), hits);
    // Two cycles share A. Keep the full group but don't turn it into a tour.
    files[2].1 =
        build_synthetic_ue5_uasset("/Game/A", &["/Game/B", "/Game/C"], &[(-1, 0), (-1, 1)]);
    let shorter = check(files.clone());
    assert_eq!(shorter[0].fingerprint, hit.fingerprint);
    assert_eq!(shorter[0].message, "Package header import cycle: /Game/A -> /Game/B -> /Game/A; group members: /Game/A, /Game/B, /Game/C");
    files[1].1 = build_synthetic_ue5_uasset("/Game/B", &["/Game/A"], &[]);
    assert_eq!(check(files), [] as [Diagnostic; 0]);
}

#[test]
fn deep_header_import_chain_only_reports_the_final_component() {
    let names: Vec<_> = (0..32_768).map(|i| format!("/Game/M{i:05}")).collect();
    let mut packages = BTreeMap::new();
    for (i, name) in names.iter().enumerate() {
        packages.insert(
            name.clone(),
            Package {
                path: Utf8Path::new(name),
                imports: names.get(i + 1).cloned().into_iter().collect(),
            },
        );
    }
    let mut hits = Vec::new();
    detect_uasset_cycles(&packages, &mut hits);
    assert_eq!(hits, [] as [Diagnostic; 0]);
    packages
        .get_mut(&names[0])
        .unwrap()
        .imports
        .insert(names[0].clone());
    packages
        .get_mut(&names[32767])
        .unwrap()
        .imports
        .insert(names[32766].clone());
    detect_uasset_cycles(&packages, &mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location.path, "/Game/M32766");
    assert_eq!(
        hits[0].message,
        "Package header import cycle: /Game/M32766 -> /Game/M32767 -> /Game/M32766"
    );
}
