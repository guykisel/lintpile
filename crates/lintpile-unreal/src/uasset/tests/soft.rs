use super::*;
use crate::uasset::registry::HeaderGap;

// Independently encode the end of the summary through SearchableNamesOffset.
// Empty import table, one name and two references to numbered variants.
fn fixture(ue5: i32, extension_words: usize, big: bool) -> Vec<u8> {
    let word = |x: i32| {
        if big {
            x.to_be_bytes()
        } else {
            x.to_le_bytes()
        }
    };
    let mut bytes = Vec::from(if big {
        PACKAGE_FILE_TAG_LE.to_be_bytes()
    } else {
        PACKAGE_FILE_TAG_LE.to_le_bytes()
    });
    if ue5 == 0 {
        bytes.extend([-7, 0, 522, 0].into_iter().flat_map(word));
    } else {
        bytes.extend([-8, 0, 522, ue5, 0].into_iter().flat_map(word));
    }
    if ue5 >= 1016 {
        bytes.extend([0; 20]);
    } else {
        bytes.extend(word(0));
    }
    let total = bytes.len();
    bytes.extend(word(0));
    if ue5 >= 1016 {
        bytes.extend(word(0));
    }
    bytes.extend([0, 0, 1].into_iter().flat_map(word));
    let name = bytes.len();
    bytes.extend(word(0));
    if ue5 >= 1008 {
        bytes.extend([0; 8]);
    }
    bytes.extend([0; 28]); // localization, gatherable text, exports and imports
    bytes.extend(vec![0; 4 * extension_words]);
    bytes.extend([0, 2, 0, 0].into_iter().flat_map(word));
    let names = i32::try_from(bytes.len()).unwrap();
    bytes[name..name + 4].copy_from_slice(&word(names));
    let start = bytes.len() - 8;
    bytes.extend(word(10));
    bytes.extend(b"/Game/A+B\0");
    bytes.extend([0; 4]);
    let offset = i32::try_from(bytes.len()).unwrap();
    bytes[start..start + 4].copy_from_slice(&word(offset));
    bytes.extend([0, 1, 0, 8].into_iter().flat_map(word));
    bytes[total..total + 4].copy_from_slice(&word(offset + 16));
    bytes
}

#[test]
fn soft_tables_follow_versioned_fields_and_preserve_numbers() {
    for (version, words) in [
        (0, 0),
        (1007, 0),
        (1008, 0),
        (1013, 0),
        (1014, 1),
        (1015, 5),
        (1016, 5),
        (1018, 5),
    ] {
        for big in [false, true] {
            let bytes = fixture(version, words, big);
            let header = parse_uasset_header(&bytes).unwrap();
            assert!(header.import_table_complete && header.imported_packages.is_empty());
            assert_eq!(
                soft_package_references(&bytes),
                Ok(["/Game/A+B_0".into(), "/Game/A+B_7".into()].into())
            );
            for end in 0..bytes.len() {
                assert!(soft_package_references(&bytes[..end]).is_err());
            }
        }
    }
}

#[test]
fn soft_refusal_does_not_publish_partial_results_or_change_imports() {
    let bytes = fixture(1018, 5, false);
    let n = bytes.len();
    let names = parse_uasset_header(&bytes).unwrap().name_offset;
    for (at, value) in [
        (names - 12, -1),
        (names - 12, 100_001),
        (names - 8, 0),
        (names - 8, 1),
        (names - 8, i32::MAX),
        (names - 4, i32::try_from(n - 1).unwrap()),
        (n - 8, 1),
        (n - 4, -1),
    ] {
        let mut bad = bytes.clone();
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(soft_package_references(&bad), Err(HeaderGap::Invalid));
        assert!(parse_uasset_header(&bad).unwrap().import_table_complete);
    }
    let mut empty = bytes;
    empty[names - 12..names - 4].fill(0);
    assert_eq!(soft_package_references(&empty), Ok(BTreeSet::new()));
    assert_eq!(
        soft_package_references(&fixture(1019, 5, false)),
        Err(HeaderGap::Unsupported)
    );
}

#[test]
fn an_import_row_is_not_a_soft_table_even_if_its_first_name_looks_valid() {
    let mut bytes = fixture(1013, 0, false);
    let summary_end = parse_uasset_header(&bytes).unwrap().name_offset;
    let start = bytes.len() - 16;
    bytes[summary_end - 24..summary_end - 20].copy_from_slice(&1_i32.to_le_bytes());
    bytes[summary_end - 20..summary_end - 16]
        .copy_from_slice(&i32::try_from(start).unwrap().to_le_bytes());
    bytes.extend([0; 24]);
    let total = i32::try_from(bytes.len()).unwrap();
    bytes[28..32].copy_from_slice(&total.to_le_bytes());
    let imports = parse_uasset_header(&bytes).unwrap();
    assert!(imports.import_table_complete && imports.imported_packages.contains("/Game/A+B_0"));
    assert_eq!(soft_package_references(&bytes), Err(HeaderGap::Invalid));
}

#[test]
fn older_string_references_are_not_name_indices() {
    let mut bytes = fixture(0, 0, false);
    // Before 516 the summary has no localization ID. Keep both absolute offsets
    // unchanged by replacing the removed word with padding before the name map.
    let names = parse_uasset_header(&bytes).unwrap().name_offset;
    bytes.copy_within(names - 16..names, names - 20);
    bytes[12..16].copy_from_slice(&514_i32.to_le_bytes());
    assert_eq!(soft_package_references(&bytes).unwrap().len(), 2);
    bytes[12..16].copy_from_slice(&513_i32.to_le_bytes());
    assert_eq!(soft_package_references(&bytes), Err(HeaderGap::Unsupported));
}

#[test]
fn registry_scores_plus_names_without_interpreting_them_as_a_cook_list() {
    use crate::uasset::registry::{compare, Header};
    let source = "/Game/Label+Variant";
    let target = "/Game/A+B_0";
    let export = serde_json::json!({"version":1, "engine":"5.9", "revision":"test",
        "sources":[{"package":source,"queries":{"all":[target],"hard":[],"soft":[target],
        "hard_game":[],"hard_editor":[],"soft_game":[target],"soft_editor":[]}}]});
    let bytes = fixture(1018, 5, false);
    let headers = [(source.into(), Header::from_soft_prefix(&bytes))].into();
    let report = compare("5.9", "test", headers, export.to_string().as_bytes()).unwrap();
    assert_eq!(report.score.candidates, 2);
    assert_eq!(report.score.confirmed_soft, 1);
    assert_eq!(report.compared[source].soft, [target.into()].into());
    assert_eq!(
        report.compared[source].unconfirmed,
        ["/Game/A+B_7".into()].into()
    );
}

#[test]
fn soft_extension_needs_a_valid_range_and_room_for_every_numbered_row() {
    let mut bytes = fixture(1018, 5, false);
    let names = parse_uasset_header(&bytes).unwrap().name_offset;
    let start = bytes.len() - 16;
    let pad = UnrealLinterConfig::DEFAULT_HEADER_BYTES;
    bytes.splice(names..names, vec![0; pad]);
    let end = bytes.len();
    // Saved hash layout: TotalHeaderSize, SoftPackageReferencesOffset, NameOffset.
    for (field, value) in [(44, end), (names - 8, start + pad), (64, names + pad)] {
        bytes[field..field + 4].copy_from_slice(&i32::try_from(value).unwrap().to_le_bytes());
    }
    let view = PackageTable::Soft;
    assert_eq!(view.extension(&bytes[..pad], end - 1), None);
    assert_eq!(view.extension(&bytes[..pad], end + 99), Some(end));
    assert_eq!(PackageTable::Imports.extension(&bytes[..pad], end), None);
    assert_eq!(
        soft_package_references(&bytes[..end - 1]),
        Err(HeaderGap::Incomplete)
    );
    assert_eq!(
        soft_package_references(&bytes),
        Ok(["/Game/A+B_0".into(), "/Game/A+B_7".into()].into())
    );
    bytes[names - 8..names - 4].copy_from_slice(&i32::MAX.to_le_bytes());
    assert_eq!(view.extension(&bytes[..pad], usize::MAX), None);
}
