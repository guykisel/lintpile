#[path = "../examples/loose_assets.rs"]
mod assets;
use assets::{extent, mismatch, Role};
use lintpile_formats::{probe, Extent, Gap, Signature};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde\0\0\0\x0cIDATx\x9cc```\0\0\0\x04\0\x01\xf6\x178U\0\0\0\0IEND\xaeB`\x82";

#[test]
fn one_prefix_different_questions() {
    assets::main();
    let png = probe(Some(PNG), Some(PNG.len() as u64)).unwrap();
    assert_eq!(png.range(), 0..16);
    assert_eq!(png.signature(), Signature::PngWithIhdr);
    assert!(!mismatch(Role::LooseImage, "png", png));
    assert!(mismatch(Role::LooseImage, "JPEG", png));
    assert_eq!(extent(Role::LooseImage, png), Extent::MeetsMinimum);
    assert_eq!(extent(Role::RawBuffer, png), Extent::Unsupported);
    assert_eq!(
        probe(Some(&PNG[..16]), None).unwrap().extent(),
        Extent::UnknownLength
    );
    for budget in 0..=PNG.len() {
        let result = probe(Some(&PNG[..budget]), Some(PNG.len() as u64));
        if budget < 8 {
            assert_eq!(result, Err(Gap::Insufficient));
            continue;
        }
        let hit = result.unwrap();
        assert_eq!(hit.range(), 0..if budget < 16 { 8 } else { 16 });
        assert_eq!(mismatch(Role::LooseImage, "jpg", hit), budget >= 16);
        assert_eq!(hit.extent(), Extent::MeetsMinimum);
    }
    let short = probe(Some(&PNG[..8]), Some(8)).unwrap();
    assert_eq!(short.signature(), Signature::Png);
    assert_eq!(
        short.extent(),
        Extent::TooShort {
            minimum: 57,
            actual: 8
        }
    );
    assert_eq!(
        probe(Some(&PNG[..16]), Some(56)).unwrap().extent(),
        Extent::TooShort {
            minimum: 57,
            actual: 56
        }
    );
    assert_eq!(
        probe(Some(&PNG[..16]), Some(57)).unwrap().extent(),
        Extent::MeetsMinimum
    );
}

#[test]
fn no_suffix_fallback_no_search_and_no_hydration() {
    assert_eq!(probe(None, Some(0)), Err(Gap::Unavailable));
    assert_eq!(probe(Some(b""), Some(0)), Err(Gap::Empty));
    assert_eq!(probe(Some(b""), None), Err(Gap::Insufficient));
    assert_eq!(probe(Some(PNG), Some(8)), Err(Gap::InconsistentLength));
    for raw in [
        b"glTF\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
        b"RIFF1234WEBP",
        b"\0\x01\x02",
    ] {
        assert_eq!(probe(Some(raw), None), Err(Gap::Unrecognized));
    }
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "ab".repeat(32),
        PNG.len()
    );
    let lfs = probe(Some(pointer.as_bytes()), Some(pointer.len() as u64)).unwrap();
    assert_eq!(lfs.signature(), Signature::LfsVersion);
    assert_eq!(lfs.range(), 0..pointer.find('\n').unwrap() + 1);
    let html = probe(Some(b"<!DOCTYPE html><title>404</title>"), None).unwrap();
    assert_eq!(html.signature(), Signature::Html);
    let lf = probe(Some(b"\x89PNG\n\x1a\n\0\0\0\rIHDR"), None).unwrap();
    assert_eq!(lf.signature(), Signature::LfNormalizedPng);
    assert_eq!(lf.range(), 0..15);
    for hit in [lfs, html, lf] {
        assert!(!mismatch(Role::LooseImage, "jpg", hit));
        assert_eq!(hit.extent(), Extent::Unsupported);
    }
}

#[test]
fn require_more_than_three_jpeg_bytes_but_not_jfif() {
    for marker in [0xe0, 0xe1, 0xdb, 0xc2] {
        let bytes = [255, 216, 255, marker, 0, 16];
        let jpeg = probe(Some(&bytes), None).unwrap();
        assert_eq!(jpeg.signature(), Signature::JpegSegment);
        assert_eq!(jpeg.range(), 0..6);
        assert!(mismatch(Role::LooseImage, "PNG", jpeg));
        assert!(!mismatch(Role::LooseImage, "jpg", jpeg));
        assert!(!mismatch(Role::Processed, "png", jpeg));
    }
    for short in [b"\xff\xd8\xff".as_slice(), b"\xff\xd8\xff\xe0\0\x01"] {
        let hit = probe(Some(short), None).unwrap();
        assert_eq!(hit.signature(), Signature::Jpeg);
        assert!(!mismatch(Role::LooseImage, "png", hit));
    }
}

#[test]
fn declared_wave_boundary_is_not_a_tail_check() {
    let bytes = b"RIFF\x2c\0\0\0WAVE";
    let hit = probe(Some(bytes), Some(51)).unwrap();
    assert_eq!(hit.range(), 0..12);
    assert_eq!(
        extent(Role::LooseWave, hit),
        Extent::TooShort {
            minimum: 52,
            actual: 51
        }
    );
    let damaged = b"RIFF\x2c\0\0\0WAVEbad!";
    assert_eq!(
        probe(Some(damaged), Some(52)).unwrap().extent(),
        Extent::MeetsMinimum
    );
    assert_eq!(
        probe(Some(b"RIFF\xff\xff\xff\xffWAVE"), Some(12))
            .unwrap()
            .extent(),
        Extent::TooShort {
            minimum: 4_294_967_303,
            actual: 12
        }
    );
}

#[test]
fn png_chunk_end_uses_object_length_not_read_budget() {
    let mut prefix = PNG[..64].to_vec();
    prefix[33..37].copy_from_slice(&2130_u32.to_be_bytes());
    let short = Extent::TooShort {
        minimum: 2175, // 33 + length, type, 2130 bytes and CRC
        actual: 64,
    };
    for budget in 16..=64 {
        let hit = probe(Some(&prefix[..budget]), Some(64)).unwrap();
        assert_eq!(hit.range(), 0..16);
        assert_eq!(hit.signature(), Signature::PngWithIhdr);
        assert_eq!(
            extent(Role::LooseImage, hit),
            if budget < 41 {
                Extent::MeetsMinimum
            } else {
                short
            }
        );
        assert_eq!(extent(Role::RawBuffer, hit), Extent::Unsupported);
    }
    let check = |total| probe(Some(&prefix), total).unwrap().extent();
    assert_eq!(check(None), Extent::UnknownLength);
    assert_eq!(check(Some(2187)), Extent::MeetsMinimum);
    assert_eq!(check(Some(2175)), Extent::MeetsMinimum);
    assert_eq!(
        check(Some(2174)),
        Extent::TooShort {
            minimum: 2175,
            actual: 2174
        }
    );
}

#[test]
fn png_follows_chunk_boundaries_not_payload_or_trailing_bytes() {
    let mut bytes = PNG[..33].to_vec();
    bytes.extend_from_slice(b"\0\0\0\x08tEXt\xff\xff\xff\xffIDAT\0\0\0\0");
    bytes.extend_from_slice(&PNG[33..]);
    bytes.extend_from_slice(b"\xff\xff\xff\xffIDAT");
    let full = probe(Some(&bytes), Some(bytes.len() as u64)).unwrap();
    assert_eq!(full.extent(), Extent::MeetsMinimum);
    // After the ancillary chunk, the real IDAT header ends at byte 61.
    let cut = probe(Some(&bytes[..61]), Some(61)).unwrap();
    assert_eq!(
        cut.extent(),
        Extent::TooShort {
            minimum: 77,
            actual: 61
        }
    );
    bytes[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
    let huge = probe(Some(&bytes[..41]), Some(64)).unwrap();
    assert_eq!(
        huge.extent(),
        Extent::TooShort {
            minimum: 4_294_967_340,
            actual: 64
        }
    );
}

#[test]
fn catalog_fills_gaps_without_overriding_or_completing_local_probes() {
    use lintpile_formats::{identify, Format, PackageOrder};
    for head in [
        &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..],
        b"\x89PNG\n\x1a\n\0\0\0\rIHDR",
        b"\xff\xd8\xff\xe1\0\x02",
        b"RIFF\x18\0\0\0WAVE",
        b"version https://git-lfs.github.com/spec/v1\n",
    ] {
        assert_eq!(
            identify(Some(head), Some(60)),
            probe(Some(head), Some(60)).map(Format::Probed)
        );
    }
    assert_eq!(identify(None, None), Err(Gap::Unavailable));
    assert_eq!(identify(Some(b""), Some(0)), Err(Gap::Empty));
    assert_eq!(
        identify(Some(b"DDS "), Some(3)),
        Err(Gap::InconsistentLength)
    );
    for prefix in [&b"\x89PNG"[..], b"\xc1\x83", b"\x9e\x2a\x83", b"RIFF"] {
        assert_eq!(identify(Some(prefix), None), Err(Gap::Insufficient));
    }
    for (bytes, order) in [
        (b"\xc1\x83\x2a\x9e", PackageOrder::Little),
        (b"\x9e\x2a\x83\xc1", PackageOrder::Big),
    ] {
        assert_eq!(
            identify(Some(bytes), None),
            Ok(Format::UnrealPackage(order))
        );
    }
    assert_eq!(identify(Some(b"bplist"), None), Err(Gap::Insufficient));
    assert_eq!(identify(Some(b"bplist00"), None), Ok(Format::BinaryPlist));
    for (bytes, mime) in [
        (&b"fLaC"[..], "audio/x-flac"),
        (b"\0asm\x01\0\0\0", "application/wasm"),
        (b"SQLite format 3\0", "application/vnd.sqlite3"),
    ] {
        assert!(
            matches!(identify(Some(bytes), None), Ok(Format::Catalog {media_type, ..}) if media_type == mime),
            "{mime}"
        );
    }
    assert_eq!(
        identify(Some(b"no signature here"), None),
        Err(Gap::Unrecognized)
    );
}

#[test]
fn raw_pixmap_reserves_whitespace_pixels_without_trusting_the_tail() {
    use lintpile_formats::{identify, Format};
    for (header, bytes) in [
        (&b"P6\n2 1\n255\n"[..], 6),
        (b"P6 # header\r\n1\x0b1\n65535 ", 6),
        (b"P6 1\t# comment\n1 1\n", 3),
    ] {
        let offset = header.len();
        let minimum = offset as u64 + bytes;
        let prefix = [header, b"\n "].concat();
        for (size, expected) in [
            (None, Extent::UnknownLength),
            (Some(minimum), Extent::MeetsMinimum),
            (
                Some(minimum - 1),
                Extent::TooShort {
                    minimum,
                    actual: minimum - 1,
                },
            ),
        ] {
            let Ok(Format::RawPixmap(header)) = identify(Some(&prefix), size) else {
                panic!("missing pixmap")
            };
            assert_eq!(header.raster_start(), offset);
            assert_eq!(header.extent(), expected);
        }
    }
    for input in [
        "P3 1 1 255\n",
        "P6 dialogue",
        "P61 1 1\n",
        "P6 1 0 255 ",
        "P6 1 1 65536\n",
        "P6 18446744073709551615 1 255 ",
    ] {
        assert!(!matches!(
            identify(Some(input.as_bytes()), None),
            Ok(Format::RawPixmap(_))
        ));
    }
    for input in [
        "P6 1 1 255".to_string(),
        format!("P6 #{}\n1 1 255\n", "x".repeat(8192)),
    ] {
        assert_eq!(
            identify(Some(input.as_bytes()), None),
            Err(Gap::Insufficient)
        );
    }
}
