use lintpile_formats::{basic_lfs_pointer, pe_extent, Extent, Gap};

fn image(magic: u16, optional: u16) -> Vec<u8> {
    let mut bytes = vec![0; 1024];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&128_u32.to_le_bytes());
    bytes[128..132].copy_from_slice(b"PE\0\0");
    bytes[134..136].copy_from_slice(&2_u16.to_le_bytes());
    bytes[148..150].copy_from_slice(&optional.to_le_bytes());
    bytes[152..154].copy_from_slice(&magic.to_le_bytes());
    let table = 152 + usize::from(optional);
    bytes[table + 16..table + 20].copy_from_slice(&512_u32.to_le_bytes());
    bytes[table + 20..table + 24].copy_from_slice(&512_u32.to_le_bytes());
    // Uninitialized second section has no on-disk bytes.
    bytes[table + 60..table + 64].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes
}

#[test]
fn distinguish_short_pe_object_from_partial_header_sample() {
    for (magic, optional) in [(0x10b, 224), (0x20b, 240)] {
        let bytes = image(magic, optional);
        let table_end = 152 + usize::from(optional) + 80;
        for n in 0..=table_end {
            let result = pe_extent(Some(&bytes[..n]), Some(1024));
            if n < table_end {
                assert_eq!(result, Err(Gap::Insufficient), "budget {n}");
            } else {
                assert_eq!(result, Ok(Extent::MeetsMinimum));
            }
        }
        let cut = |n, minimum| {
            assert_eq!(
                pe_extent(Some(&bytes[..n]), Some(n as u64)),
                Ok(Extent::TooShort {
                    minimum,
                    actual: n as u64
                })
            );
        };
        cut(63, 64);
        cut(64, 152);
        cut(152, table_end as u64);
        cut(table_end - 1, table_end as u64);
        cut(1023, 1024);
        assert_eq!(pe_extent(Some(&bytes), None), Ok(Extent::UnknownLength));
    }
}

#[test]
fn do_not_search_for_signatures_or_wrap_declared_pe_offsets() {
    assert_eq!(pe_extent(None, Some(0)), Err(Gap::Unavailable));
    assert_eq!(
        pe_extent(Some(b"MZ"), Some(1)),
        Err(Gap::InconsistentLength)
    );
    assert_eq!(pe_extent(Some(b"MZ"), Some(300)), Err(Gap::Insufficient));
    assert_eq!(
        pe_extent(Some(&image(0x777, 240)), Some(1024)),
        Ok(Extent::Unsupported)
    );
    let mut bytes = image(0x20b, 240);
    bytes[408..416].fill(255);
    assert_eq!(
        pe_extent(Some(&bytes), Some(1024)),
        Ok(Extent::TooShort {
            minimum: 8_589_934_590,
            actual: 1024
        })
    );
    for offset in [0_u32, 127] {
        bytes[60..64].copy_from_slice(&offset.to_le_bytes());
        assert_eq!(pe_extent(Some(&bytes), Some(1024)), Err(Gap::Unrecognized));
    }
    bytes[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        pe_extent(Some(&bytes), Some(1024)),
        Ok(Extent::TooShort {
            minimum: 4_294_967_319,
            actual: 1024
        })
    );
}

#[test]
fn require_a_complete_basic_pointer_not_a_version_line_or_payload_prefix() {
    let oid = "ab".repeat(32);
    let text = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 1024\n");
    let bytes = text.as_bytes();
    let total = Some(bytes.len() as u64);
    let ptr = basic_lfs_pointer(Some(bytes), total).unwrap();
    assert_eq!(ptr.sha256, oid);
    assert_eq!(ptr.size, 1024);
    for n in 0..bytes.len() {
        assert_eq!(
            basic_lfs_pointer(Some(&bytes[..n]), total),
            Err(Gap::Insufficient)
        );
    }
    assert_eq!(basic_lfs_pointer(Some(bytes), None), Err(Gap::Insufficient));
    assert_eq!(
        basic_lfs_pointer(Some(bytes), Some(1024)),
        Err(Gap::Insufficient)
    );
    assert_eq!(basic_lfs_pointer(None, total), Err(Gap::Unavailable));
    let parse =
        |s: &str| basic_lfs_pointer(Some(s.as_bytes()), Some(s.len() as u64)).map(|p| p.size);
    assert_eq!(
        parse(&text.replace("1024", "9223372036854775807")),
        Ok(i64::MAX as u64)
    );
    for invalid in ["0", "01", "+1", "-1", "9223372036854775808", "1\nsize 1024"] {
        assert_eq!(
            parse(&text.replace("1024", invalid)),
            Err(Gap::Unrecognized)
        );
    }
    for other in [
        text.replace("v1", "v2"),
        text.replace(&oid, &oid.to_uppercase()),
        text.replace(&oid, "aa"),
        text.replace('\n', "\r\n"),
        text.trim_end().to_owned(),
        text.replace("oid ", "ext-0-test abc\noid "),
    ] {
        assert_eq!(parse(&other), Err(Gap::Unrecognized));
    }
}

#[path = "../examples/plugin.rs"]
mod plugin;

#[test]
fn stage_changes_the_requirement_not_the_bytes() {
    use plugin::{inspect, Plugin, Stage};
    plugin::main();
    let hydrated = image(0x20b, 240);
    assert_eq!(
        inspect(Stage::Import, Some(&hydrated), Some(1024)),
        Ok(Plugin::ImageExtent(Extent::MeetsMinimum))
    );
    assert_eq!(
        inspect(Stage::LfsIndex, Some(&hydrated), Some(1024)),
        Err(Gap::Unrecognized)
    );
    let marker = b"version https://git-lfs.github.com/spec/v1\n";
    for stage in [Stage::Import, Stage::LfsIndex] {
        assert_eq!(
            inspect(stage, Some(marker), Some(128)),
            Err(Gap::Insufficient)
        );
    }
    assert_eq!(
        inspect(Stage::Import, None, Some(1024)),
        Err(Gap::Unavailable)
    );
}

#[test]
fn respect_pe_layout_and_section_count_limits() {
    let mut bytes = image(0x20b, 112);
    let inspect = |b: &[u8]| pe_extent(Some(b), Some(b.len() as u64));
    assert_eq!(inspect(&bytes), Ok(Extent::MeetsMinimum));
    bytes[148] = 111;
    assert_eq!(inspect(&bytes), Err(Gap::Unrecognized));
    bytes[148] = 112;
    bytes[134] = 96;
    assert_eq!(
        inspect(&bytes),
        Ok(Extent::TooShort {
            minimum: 4104,
            actual: 1024
        })
    );
    bytes[134] = 97;
    assert_eq!(inspect(&bytes), Ok(Extent::Unsupported));
    bytes[0] = 0;
    assert_eq!(inspect(&bytes), Err(Gap::Unrecognized));
}
