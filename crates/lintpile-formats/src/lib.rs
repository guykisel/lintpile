//! A small, filename-independent probe for bytes supplied by a snapshot.
//! Signatures select possible readers. They never establish validity or role.
mod delivery;
mod identify;
mod raster;
pub use identify::{identify, Format, PackageOrder, PACKAGE_FILE_TAG_LE, PACKAGE_FILE_TAG_SWAPPED};
pub use raster::RawPixmap;
pub mod payload;

pub use delivery::{basic_lfs_pointer, pe_extent, LfsPointer};
use std::ops::Range;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const IHDR: &[u8] = b"\0\0\0\rIHDR";
const NORMALIZED: &[u8] = b"\x89PNG\n\x1a\n\0\0\0\rIHDR";
const JPEG: &[u8] = b"\xff\xd8\xff";
const LFS: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signature {
    Png,
    PngWithIhdr,
    /// Includes the first chunk marker. Not evidence of who changed it.
    LfNormalizedPng,
    Jpeg,
    /// Includes a plausible first length-bearing segment, not its payload.
    JpegSegment,
    Wave {
        riff_size: u32,
    },
    /// Version line only, not a validated pointer or the referenced object.
    LfsVersion,
    Html,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Unavailable,
    Empty,
    InconsistentLength,
    /// A partial signature or zero inspection budget. Not proof of truncation.
    Insufficient,
    Unrecognized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence {
    signature: Signature,
    matched: usize,
    total: Option<u64>,
    minimum: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Unsupported,
    UnknownLength,
    TooShort {
        minimum: u64,
        actual: u64,
    },
    /// Passing a lower bound does not validate the tail, checksums or contents.
    MeetsMinimum,
}

impl Evidence {
    pub fn signature(self) -> Signature {
        self.signature
    }

    /// Half-open range of the signature, not the bytes inspected for extent.
    pub fn range(self) -> Range<usize> {
        0..self.matched
    }

    /// Compare the **whole object** length with a necessary lower bound.
    pub fn extent(self) -> Extent {
        let Some(minimum) = self.minimum else {
            return Extent::Unsupported;
        };
        Extent::compare(self.total, minimum)
    }
}

impl Extent {
    fn compare(total: Option<u64>, minimum: u64) -> Self {
        match total {
            None => Extent::UnknownLength,
            Some(actual) if actual < minimum => Extent::TooShort { minimum, actual },
            Some(_) => Extent::MeetsMinimum,
        }
    }
}

// Signature + IHDR + at least one IDAT envelope + IEND.
const PNG_MINIMUM: u64 = 8 + 25 + 12 + 12;

fn png_minimum(bytes: &[u8]) -> u64 {
    let mut end = 33_u64; // After the fixed-size IHDR, including its CRC.
    while let Ok(start) = usize::try_from(end) {
        let Some(header) = bytes.get(start..).and_then(<[u8]>::first_chunk::<8>) else {
            break;
        };
        let [a, b, c, d, ..] = *header;
        // The offset fits in a slice and the declared length is at most u32::MAX.
        end += 12 + u64::from(u32::from_be_bytes([a, b, c, d]));
        if &header[4..] == b"IEND" {
            break;
        }
    }
    end.max(PNG_MINIMUM)
}

fn sample(prefix: Option<&[u8]>, total: Option<u64>) -> Result<&[u8], Gap> {
    let bytes = prefix.ok_or(Gap::Unavailable)?;
    if total.is_some_and(|n| n < bytes.len() as u64) {
        return Err(Gap::InconsistentLength);
    }
    if total == Some(0) {
        return Err(Gap::Empty);
    }
    Ok(bytes)
}

/// Inspect a prefix beginning at byte zero. `None` is not an empty file.
/// `total` is independent size evidence for this same object, never a read
/// budget. Supply `None` for an unknown length. No allocations or I/O.
pub fn probe(prefix: Option<&[u8]>, total: Option<u64>) -> Result<Evidence, Gap> {
    let bytes = sample(prefix, total)?;
    let hit = |signature, matched| {
        let minimum = match signature {
            Signature::PngWithIhdr if total.is_some() => Some(png_minimum(bytes)),
            Signature::Png | Signature::PngWithIhdr => Some(PNG_MINIMUM),
            Signature::Wave { riff_size } => Some(u64::from(riff_size) + 8),
            Signature::Jpeg
            | Signature::JpegSegment
            | Signature::Html
            | Signature::LfsVersion
            | Signature::LfNormalizedPng => None,
        };
        Ok(Evidence {
            signature,
            matched,
            total,
            minimum,
        })
    };
    if let Some(rest) = bytes.strip_prefix(PNG) {
        return if rest.starts_with(IHDR) {
            hit(Signature::PngWithIhdr, PNG.len() + IHDR.len())
        } else {
            hit(Signature::Png, PNG.len())
        };
    }
    if let Some(rest) = bytes.strip_prefix(JPEG) {
        // Common application, quantization, Huffman and frame markers. Do not
        // require JFIF: an Exif or table segment can come first.
        return match rest {
            [0xe0..=0xef | 0xdb | 0xc4 | 0xc0..=0xc3, hi, lo, ..]
                if u16::from_be_bytes([*hi, *lo]) >= 2 =>
            {
                hit(Signature::JpegSegment, JPEG.len() + 3)
            }
            _ => hit(Signature::Jpeg, JPEG.len()),
        };
    }
    if let Some(rest) = bytes.strip_prefix(b"RIFF") {
        let Some((size, tail)) = rest.split_first_chunk::<4>() else {
            return Err(Gap::Insufficient);
        };
        if tail.starts_with(b"WAVE") {
            return hit(
                Signature::Wave {
                    riff_size: u32::from_le_bytes(*size),
                },
                12,
            );
        }
        if b"WAVE".starts_with(tail) {
            return Err(Gap::Insufficient);
        }
    }
    for (marker, signature) in [
        (NORMALIZED, Signature::LfNormalizedPng),
        (LFS, Signature::LfsVersion),
        (b"<!DOCTYPE html>", Signature::Html),
        (b"<html>", Signature::Html),
    ] {
        if bytes.starts_with(marker) {
            return hit(signature, marker.len());
        }
        if marker.starts_with(bytes) {
            return Err(Gap::Insufficient);
        }
    }
    if [PNG, JPEG, b"RIFF"]
        .iter()
        .any(|marker| marker.starts_with(bytes))
    {
        Err(Gap::Insufficient)
    } else {
        Err(Gap::Unrecognized)
    }
}
