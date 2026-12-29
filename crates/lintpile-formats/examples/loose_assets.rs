//! Two example policies for a suffix-selected loader. Project roles are
//! supplied separately: a raw buffer may start with any of these signatures.
use lintpile_formats::{probe, Evidence, Extent, Signature};

#[derive(Clone, Copy)]
pub enum Role {
    LooseImage,
    LooseWave,
    Processed,
    RawBuffer,
}

/// Only cross-format evidence strong enough for this particular loader.
pub fn mismatch(role: Role, suffix: &str, evidence: Evidence) -> bool {
    matches!(role, Role::LooseImage)
        && match evidence.signature() {
            Signature::PngWithIhdr => {
                suffix.eq_ignore_ascii_case("jpg") || suffix.eq_ignore_ascii_case("jpeg")
            }
            Signature::JpegSegment => suffix.eq_ignore_ascii_case("png"),
            Signature::Png
            | Signature::Jpeg
            | Signature::Html
            | Signature::LfsVersion
            | Signature::Wave { .. }
            | Signature::LfNormalizedPng => false,
        }
}

pub fn extent(role: Role, evidence: Evidence) -> Extent {
    match (role, evidence.signature()) {
        (Role::LooseImage, Signature::Png | Signature::PngWithIhdr)
        | (Role::LooseWave, Signature::Wave { .. }) => evidence.extent(),
        _ => Extent::Unsupported,
    }
}

pub fn main() {
    let prefix = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let Ok(hit) = probe(Some(prefix), Some(16)) else {
        return;
    };
    assert!(mismatch(Role::LooseImage, "jpg", hit));
    assert!(matches!(
        extent(Role::LooseImage, hit),
        Extent::TooShort { .. }
    ));
    for role in [Role::Processed, Role::RawBuffer, Role::LooseWave] {
        assert!(!mismatch(role, "jpg", hit));
        assert_eq!(extent(role, hit), Extent::Unsupported);
    }
}
