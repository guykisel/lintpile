//! Exercise decoded fields, not just acceptance of the package magic.
use super::{build_asset, parse_uasset_header};
use proptest::prelude::*;
use std::collections::BTreeSet;

// Independently pin each side of the import width and saved hash transitions.
const LAYOUTS: &[(i32, i32, usize)] = &[
    (519, 0, 28),
    (520, 0, 36),
    (522, 1002, 36),
    (522, 1003, 40),
    (522, 1015, 40),
    (522, 1016, 40),
    (522, 1018, 40),
];

// Literal expectations, not the reader's conversion formula.
const NUMBERS: &[(i32, &str)] = &[(0, ""), (1, "_0"), (8, "_7"), (i32::MAX, "_2147483646")];

proptest! {
    #[test]
    fn only_referenced_names_contribute_import_evidence(
        rows in prop::collection::vec((any::<bool>(), 0_usize..3, prop::array::uniform3(0_usize..NUMBERS.len())), 1..=6),
        rotation in 0_usize..7,
    ) {
        check_rows(&rows, rotation)?;
    }
}

// Minimized by dropping ClassPackage from the reader: this row imports only
// /Script/CoreUObject. Its ObjectRedirector object name is not a class match.
#[test]
fn class_package_alone_is_import_evidence() {
    check_rows(&[(false, 0, [0; 3])], 0).unwrap();
}

fn check_rows(rows: &[(bool, usize, [usize; 3])], rotation: usize) -> Result<(), TestCaseError> {
    // ObjectRedirector as an object name alone is not a redirector instance.
    let objects = ["ObjectRedirector", "/Game/A", "/Game/B"];
    let packages = ["/Script/CoreUObject", "/Script/Engine"];
    let mut names = [
        "Class",
        packages[0],
        "/Game/Unused",
        "ObjectRedirector",
        "/Game/A",
        "/Game/B",
        packages[1],
    ];
    names.rotate_left(rotation);
    let index = |name| i32::try_from(names.iter().position(|&n| n == name).unwrap()).unwrap();
    let mut expected = BTreeSet::new();
    let mut imports = Vec::new();
    for (i, &(redirector, object, [package, _, number])) in rows.iter().enumerate() {
        let suffix = NUMBERS[package].1;
        expected.insert(format!("{}{suffix}", packages[i % packages.len()]));
        let class = if redirector {
            "ObjectRedirector"
        } else {
            "Class"
        };
        imports.push((index(class), index(objects[object])));
        if object != 0 {
            expected.insert(format!("{}{}", objects[object], NUMBERS[number].1));
        }
    }
    let has_redirector = rows
        .iter()
        .any(|&(redirector, _, [_, number, _])| redirector && number == 0);

    for &(ue4, ue5, width) in LAYOUTS {
        let mut bytes = build_asset("/Game/Test", &names, &imports, ue4, ue5, width);
        // The fixture ends with the import table. Fill ClassPackage independently
        // of the reader's offsets; the original writer leaves it unset.
        let start = bytes.len() - width * rows.len();
        for (i, row) in bytes[start..].chunks_exact_mut(width).enumerate() {
            for (offset, number) in [4, 12, 24].into_iter().zip(rows[i].2) {
                row[offset..offset + 4].copy_from_slice(&NUMBERS[number].0.to_le_bytes());
            }
            row[..4].copy_from_slice(&index(packages[i % packages.len()]).to_le_bytes());
        }
        let parsed = parse_uasset_header(&bytes).unwrap();
        prop_assert_eq!(
            (parsed.file_version_ue4, parsed.file_version_ue5),
            (ue4, ue5)
        );
        prop_assert_eq!(parsed.names, names);
        prop_assert_eq!(parsed.import_offset, start);
        prop_assert_eq!(parsed.import_count, rows.len());
        prop_assert!(parsed.import_table_complete);
        prop_assert_eq!(&parsed.imported_packages, &expected);
        prop_assert_eq!(parsed.has_object_redirector, has_redirector);

        // One missing byte must withhold all evidence, even from earlier rows.
        bytes.pop();
        let partial = parse_uasset_header(&bytes).unwrap();
        prop_assert!(!partial.import_table_complete);
        prop_assert!(partial.imported_packages.is_empty());
        prop_assert!(!partial.has_object_redirector);
    }
    Ok(())
}

#[test]
fn one_stem_can_name_three_distinct_imports() {
    let names = ["ObjectRedirector", "/Game/Ramp"];
    let mut bytes = build_asset("/Game/Palette", &names, &[(0, 1); 3], 522, 1018, 40);
    let start = bytes.len() - 120;
    for (row, number) in bytes[start..]
        .as_chunks_mut::<40>()
        .0
        .iter_mut()
        .zip([0_i32, 1, 8])
    {
        row[12..16].copy_from_slice(&1_i32.to_le_bytes());
        row[24..28].copy_from_slice(&number.to_le_bytes());
    }
    let header = parse_uasset_header(&bytes).unwrap();
    assert_eq!(
        header.imported_packages,
        BTreeSet::from([
            "/Game/Ramp".into(),
            "/Game/Ramp_0".into(),
            "/Game/Ramp_7".into()
        ])
    );
    assert!(!header.has_object_redirector);
    bytes[start + 12..start + 16].fill(0);
    assert!(parse_uasset_header(&bytes).unwrap().has_object_redirector);

    for offset in [4, 12, 24] {
        let mut invalid = bytes.clone();
        let pos = start + 80 + offset;
        invalid[pos..pos + 4].copy_from_slice(&i32::MIN.to_le_bytes());
        let partial = parse_uasset_header(&invalid).unwrap();
        assert!(!partial.import_table_complete);
        assert!(partial.imported_packages.is_empty());
        assert!(!partial.has_object_redirector);
    }
}

#[test]
fn swapped_import_numbers_are_not_native_endian() {
    // A UE4 summary, one hashed name and one 28-byte import.
    let mut bytes = 0x9E2A_83C1_u32.to_be_bytes().to_vec();
    for word in [-7_i32, 0, 519, 0, 0, 121, 0, 0, 1, 76, 0, 0, 0, 0, 0, 1, 93] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.resize(76, 0);
    bytes.extend_from_slice(&9_i32.to_be_bytes());
    bytes.extend_from_slice(b"/Game/UI\0");
    bytes.extend_from_slice(&[0; 4]);
    for word in [-1_i32, 0, -1, 0, 0, 0, 8] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    let header = parse_uasset_header(&bytes).unwrap();
    assert!(header.import_table_complete);
    assert_eq!(
        header.imported_packages,
        BTreeSet::from(["/Game/UI_7".into()])
    );
}

#[test]
fn numbered_expansion_is_bounded_even_with_one_name_map_entry() {
    let stem = format!("/{}", "s".repeat(65_533));
    for rows in [128, 129] {
        let mut bytes = build_asset("/Game/Test", &[&stem], &vec![(-1, 0); rows], 519, 0, 28);
        let start = bytes.len() - rows * 28;
        for row in bytes[start..].as_chunks_mut::<28>().0 {
            row[24..28].copy_from_slice(&1_i32.to_le_bytes());
        }
        let header = parse_uasset_header(&bytes).unwrap();
        assert_eq!(header.import_table_complete, rows == 128);
        assert_eq!(header.imported_packages.len(), usize::from(rows == 128));
    }
}
