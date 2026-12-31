use crate::{sample, Extent, Gap, LFS};

/// Claims in a basic Git LFS v1 pointer, not evidence about the referenced bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LfsPointer<'a> {
    pub sha256: &'a str,
    pub size: u64,
}

/// Recognize only complete, canonical three-line pointers for nonempty objects.
/// A gap (including an extension or unknown version) does not prove hydration.
pub fn basic_lfs_pointer(prefix: Option<&[u8]>, total: Option<u64>) -> Result<LfsPointer<'_>, Gap> {
    let bytes = sample(prefix, total)?;
    if total != Some(bytes.len() as u64) {
        return Err(Gap::Insufficient);
    }
    if bytes.len() >= 1024 {
        return Err(Gap::Unrecognized);
    }
    let fields = bytes
        .strip_prefix(LFS)
        .and_then(|b| b.strip_prefix(b"oid sha256:"))
        .and_then(|b| b.strip_suffix(b"\n"))
        .and_then(|b| std::str::from_utf8(b).ok())
        .ok_or(Gap::Unrecognized)?;
    let (sha256, decimal) = fields.split_once("\nsize ").ok_or(Gap::Unrecognized)?;
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || !matches!(decimal.as_bytes().first(), Some(b'1'..=b'9'))
    {
        return Err(Gap::Unrecognized);
    }
    // Git LFS reads a signed 64-bit decimal; zero is stored as an empty file.
    let size = decimal.parse::<i64>().map_err(|_| Gap::Unrecognized)?;
    Ok(LfsPointer {
        sha256,
        size: size.cast_unsigned(),
    })
}

/// Check an expected Windows PE image, not an arbitrary DOS executable.
/// A known short object can fail before the next header is available. Otherwise
/// require the PE32/PE32+ section table, not the bytes of each section.
/// This does not validate directories, section contents, machine or trust.
pub fn pe_extent(prefix: Option<&[u8]>, total: Option<u64>) -> Result<Extent, Gap> {
    let bytes = sample(prefix, total)?;
    if !bytes.starts_with(b"MZ") {
        return Err(if b"MZ".starts_with(bytes) {
            Gap::Insufficient
        } else {
            Gap::Unrecognized
        });
    }
    let Some(dos) = bytes.first_chunk::<64>() else {
        return missing_header(total, 64);
    };
    let offset = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
    if offset < 64 {
        return Err(Gap::Unrecognized);
    }
    // Four signature bytes followed by the 20-byte COFF header.
    let coff_end = u64::from(offset) + 24;
    let nt = bytes.get(offset as usize..).unwrap_or_default();
    let Some(header) = nt.first_chunk::<24>() else {
        return missing_header(total, coff_end);
    };
    if !header.starts_with(b"PE\0\0") {
        return Err(Gap::Unrecognized);
    }
    let count = u16::from_le_bytes([header[6], header[7]]);
    let optional = u16::from_le_bytes([header[20], header[21]]);
    if !(1..=96).contains(&count) || optional < 2 {
        return Ok(Extent::Unsupported);
    }
    let table_start = 24 + usize::from(optional);
    let table_end = table_start + 40 * usize::from(count);
    let mut minimum = u64::from(offset) + table_end as u64;
    let Some(magic) = nt[24..].first_chunk::<2>() else {
        return missing_header(total, minimum);
    };
    let fixed = match u16::from_le_bytes(*magic) {
        0x10b => 96,
        0x20b => 112,
        _ => return Ok(Extent::Unsupported),
    };
    if optional < fixed {
        return Err(Gap::Unrecognized);
    }
    let Some(table) = nt.get(table_start..table_end) else {
        return missing_header(total, minimum);
    };
    for section in table.as_chunks::<40>().0 {
        let size = u32::from_le_bytes([section[16], section[17], section[18], section[19]]);
        if size != 0 {
            let start = u32::from_le_bytes([section[20], section[21], section[22], section[23]]);
            minimum = minimum.max(u64::from(start) + u64::from(size));
        }
    }
    Ok(Extent::compare(total, minimum))
}

fn missing_header(total: Option<u64>, minimum: u64) -> Result<Extent, Gap> {
    if let Some(actual) = total.filter(|&n| n < minimum) {
        return Ok(Extent::TooShort { minimum, actual });
    }
    Err(Gap::Insufficient)
}
