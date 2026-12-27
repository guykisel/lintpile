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

proptest! {
    #[test]
    fn only_referenced_names_contribute_import_evidence(
        rows in prop::collection::vec((any::<bool>(), 0_usize..3), 1..=6),
        rotation in 0_usize..7,
    ) {
        check_rows(&rows, rotation)?;
    }
}

// Minimized by dropping ClassPackage from the reader: this row imports only
// /Script/CoreUObject. Its ObjectRedirector object name is not a class match.
#[test]
fn class_package_alone_is_import_evidence() {
    check_rows(&[(false, 0)], 0).unwrap();
}

fn check_rows(rows: &[(bool, usize)], rotation: usize) -> Result<(), TestCaseError> {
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
    let mut expected: BTreeSet<_> = packages
        .iter()
        .take(rows.len())
        .map(|name| (*name).to_owned())
        .collect();
    let mut imports = Vec::new();
    for &(redirector, object) in rows {
        let class = if redirector {
            "ObjectRedirector"
        } else {
            "Class"
        };
        imports.push((index(class), index(objects[object])));
        if object != 0 {
            expected.insert(objects[object].to_owned());
        }
    }
    let has_redirector = rows.iter().any(|&(redirector, _)| redirector);

    for &(ue4, ue5, width) in LAYOUTS {
        let mut bytes = build_asset("/Game/Test", &names, &imports, ue4, ue5, width);
        // The fixture ends with the import table. Fill ClassPackage independently
        // of the reader's offsets; the original writer leaves it unset.
        let start = bytes.len() - width * rows.len();
        for (i, row) in bytes[start..].chunks_exact_mut(width).enumerate() {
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
