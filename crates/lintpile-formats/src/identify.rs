//! Identification from a prefix, not validation. Prefer local evidence (which
//! can describe damage or retain extents) to a generic signature match.
use crate::{probe, Evidence, Gap, Signature};

pub(crate) const PREFIX_LIMIT: usize = 8192;

pub const PACKAGE_FILE_TAG_LE: u32 = 0x9E2A_83C1;
pub const PACKAGE_FILE_TAG_SWAPPED: u32 = 0xC183_2A9E;

/// The package tag says nothing about supported versions or available tables.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageOrder {
    Little,
    Big,
}

impl PackageOrder {
    pub fn from_tag(tag: u32) -> Option<Self> {
        match tag {
            PACKAGE_FILE_TAG_LE => Some(Self::Little),
            PACKAGE_FILE_TAG_SWAPPED => Some(Self::Big),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Probed(Evidence),
    UnrealPackage(PackageOrder),
    BinaryPlist,
    RawPixmap(crate::RawPixmap),
    /// Generic signature only. Not evidence of the end of a container.
    Catalog {
        extension: &'static str,
        media_type: &'static str,
    },
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::UnrealPackage(_) => "Unreal package",
            Self::BinaryPlist => "binary property list",
            Self::RawPixmap(_) => "raw PPM",
            Self::Catalog { media_type, .. } => media_type,
            Self::Probed(evidence) => match evidence.signature() {
                Signature::Png | Signature::PngWithIhdr => "PNG",
                Signature::LfNormalizedPng => "LF-normalized PNG",
                Signature::Jpeg | Signature::JpegSegment => "JPEG",
                Signature::Wave { .. } => "WAVE",
                Signature::Html => "HTML",
                Signature::LfsVersion => "Git LFS pointer",
            },
        }
    }
}

/// Inspect at most 8 KiB of supplied bytes. Never pass the sample length as
/// the object length unless the sample is known to be complete. A partial
/// local signature stays insufficient even if a weaker matcher would accept it.
pub fn identify(prefix: Option<&[u8]>, total: Option<u64>) -> Result<Format, Gap> {
    let bytes = super::sample(prefix, total)?;
    let head = bytes.get(..PREFIX_LIMIT).unwrap_or(bytes);
    match probe(Some(head), total) {
        Ok(hit) => return Ok(Format::Probed(hit)),
        Err(Gap::Unrecognized) => {}
        Err(gap) => return Err(gap),
    }
    if let Some(tag) = head.first_chunk::<4>() {
        if let Some(order) = PackageOrder::from_tag(u32::from_le_bytes(*tag)) {
            return Ok(Format::UnrealPackage(order));
        }
    } else if [PACKAGE_FILE_TAG_LE, PACKAGE_FILE_TAG_SWAPPED]
        .iter()
        .any(|tag| tag.to_le_bytes().starts_with(head))
    {
        return Err(Gap::Insufficient);
    }
    // This extension also covers ordinary XML. Match the binary version, not
    // just the word "bplist" or the name of the file.
    if head.starts_with(b"bplist00") {
        return Ok(Format::BinaryPlist);
    }
    if b"bplist00".starts_with(head) {
        return Err(Gap::Insufficient);
    }
    match crate::RawPixmap::probe(head, total) {
        Ok(pixmap) => return Ok(Format::RawPixmap(pixmap)),
        Err(Gap::Unrecognized) => {}
        Err(gap) => return Err(gap),
    }
    let format = infer::get(head).ok_or(Gap::Unrecognized)?;
    Ok(Format::Catalog {
        extension: format.extension(),
        media_type: format.mime_type(),
    })
}
