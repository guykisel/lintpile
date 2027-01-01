use super::*;

fn words(endian: Endian) -> impl Fn(i32) -> [u8; 4] + Copy {
    move |n: i32| match endian {
        Endian::Big => n.to_be_bytes(),
        Endian::Little => n.to_le_bytes(),
    }
}

// Literal package summaries through ImportOffset. Keep one real import after
// the variable-length records: accepting the magic alone wouldn't test alignment.
fn asset(version: &[i32], custom: &[u8], target: u8, endian: Endian) -> Vec<u8> {
    let word = words(endian);
    let mut bytes = word(PACKAGE_FILE_TAG_LE.cast_signed()).to_vec();
    bytes.extend(version.iter().copied().flat_map(word));
    bytes.extend(custom);
    let names = i32::try_from(bytes.len()).unwrap() + 36;
    let imports = names + 12;
    bytes.extend(
        [imports + 28, 0, 0, 1, names, 0, 0, 1, imports, 8]
            .into_iter()
            .flat_map(word),
    );
    bytes.extend(b"/Game/");
    bytes.extend([target, 0]);
    bytes.extend([-1, 0, -1, 0, 0, 0, 0].into_iter().flat_map(word));
    bytes
}

#[test]
fn legacy_versions_align_the_import_after_distinct_custom_records() {
    for endian in [Endian::Big, Endian::Little] {
        let word = words(endian);
        let mut named = word(2).to_vec();
        named.extend([0xab; 20]);
        named.extend(word(3));
        named.extend(b"AB\0");
        named.extend([0xcd; 20]);
        named.extend(word(-2));
        named.extend(if endian == Endian::Big {
            [0, 65, 0, 0]
        } else {
            [65, 0, 0, 0]
        });
        let tagged = [1, 123, 4].into_iter().flat_map(word).collect::<Vec<_>>();
        let compact = [1, 2, 3, 4, 5, 6]
            .into_iter()
            .flat_map(word)
            .collect::<Vec<_>>();
        for (version, records) in [
            (&[-1, 864, 425, 0][..], &[][..]),
            (&[-2, 864, 425, 0], tagged.as_slice()),
            (&[-3, 864, 425, 0], &named),
            (&[-4, 425, 0], &word(0)),
            (&[-4, 425, 0], &named),
            (&[-5, 864, 425, 0], &named),
            (&[-6, 864, 425, 0], &compact),
        ] {
            let bytes = asset(version, records, b'B', endian);
            let h = parse_uasset_header(&bytes).unwrap();
            assert_eq!(h.file_version_ue4, 425);
            assert!(h.import_table_complete);
            assert_eq!(h.imported_packages, BTreeSet::from(["/Game/B".into()]));
            assert!(
                !parse_uasset_header(&bytes[..bytes.len() - 1])
                    .unwrap()
                    .import_table_complete
            );
        }
    }
}

#[test]
fn legacy_four_cycle_needs_a_return_import() {
    let mut custom = 1_i32.to_le_bytes().to_vec();
    custom.extend([0x55; 20]);
    custom.extend(2_i32.to_le_bytes());
    custom.extend(b"X\0");
    let check = |target| {
        check_uasset_workspace(
            &workspace([
                (
                    "Content/A.uasset",
                    asset(&[-4, 425, 0], &[0; 4], b'B', Endian::Little),
                ),
                (
                    "Content/B.umap",
                    asset(&[-4, 425, 0], &custom, target, Endian::Little),
                ),
            ]),
            &UnrealLinterConfig::default(),
        )
    };
    let hits = check(b'A');
    let [hit] = hits.as_slice() else {
        panic!("expected one import cycle")
    };
    assert_eq!(hit.rule_id, RULE_UASSET_CIRCULAR_REF);
    assert_eq!(hit.location.path, "Content/A.uasset");
    assert_eq!(
        hit.message,
        "Package header import cycle: /Game/A -> /Game/B -> /Game/A"
    );
    assert_eq!(check(b'C'), [] as [Diagnostic; 0]);
}

#[test]
fn missing_or_unbounded_custom_fields_stop_at_the_failed_field() {
    let prefix = asset(&[-4, 425, 0], &[], b'A', Endian::Little)[..16].to_vec();
    for count in [-1, 4097] {
        let bytes = [prefix.as_slice(), &i32::to_le_bytes(count)].concat();
        assert_eq!(
            parse_uasset_header(&bytes).unwrap_err(),
            HeaderParseError::InvalidCount("CustomVersionCount")
        );
    }
    let mut bytes = prefix;
    bytes.extend(1_i32.to_le_bytes());
    bytes.extend([0; 19]);
    assert_eq!(
        parse_uasset_header(&bytes).unwrap_err(),
        HeaderParseError::Truncated("CustomVersions")
    );
    bytes.push(0);
    for len in [i32::MIN, -32_769, 65_537] {
        let invalid = [bytes.as_slice(), &len.to_le_bytes()].concat();
        assert_eq!(
            parse_uasset_header(&invalid).unwrap_err(),
            HeaderParseError::InvalidCount("CustomVersionName")
        );
    }
    bytes.extend((-2_i32).to_le_bytes());
    bytes.extend([65, 0, 0]);
    assert_eq!(
        parse_uasset_header(&bytes).unwrap_err(),
        HeaderParseError::Truncated("CustomVersionName")
    );
}
