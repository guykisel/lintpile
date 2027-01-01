//! Synthetic package bytes shared by header parser and CLI scope tests.
#![expect(
    clippy::unwrap_used,
    reason = "fixture sizes must fit signed package offsets"
)]

const PACKAGE_FILE_TAG_LE: u32 = 0x9E2A_83C1;

/// Synthesizes a valid minimal UE5 `FPackageFileSummary` + `NameMap` for unit testing.
pub fn build_synthetic_ue5_uasset(
    package_name: &str,
    names: &[&str],
    imports: &[(i32, i32)],
) -> Vec<u8> {
    build_asset(package_name, names, imports, 522, 1008, 40)
}

/// Fixtures pin row widths independently of the reader's version gates.
pub fn build_asset(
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

/// Append a narrow string in the fixture format.
pub fn write_fstring(buf: &mut Vec<u8>, s: &str) {
    if s.is_empty() {
        buf.extend_from_slice(&0i32.to_le_bytes());
        return;
    }
    let len = i32::try_from(s.len() + 1).unwrap();
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
}
