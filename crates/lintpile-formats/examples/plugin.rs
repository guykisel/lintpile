//! Example policy for a plugin expected to be a PE image at import time.
//! The caller supplies the stage and bytes from that snapshot only.
use lintpile_formats::{basic_lfs_pointer, pe_extent, Extent, Gap, LfsPointer};

#[derive(Clone, Copy)]
pub enum Stage {
    LfsIndex,
    Import,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plugin<'a> {
    StoredPointer(LfsPointer<'a>),
    MissingPayload(LfsPointer<'a>),
    ImageExtent(Extent),
}

pub fn inspect(stage: Stage, prefix: Option<&[u8]>, total: Option<u64>) -> Result<Plugin<'_>, Gap> {
    match stage {
        Stage::LfsIndex => basic_lfs_pointer(prefix, total).map(Plugin::StoredPointer),
        Stage::Import => match pe_extent(prefix, total) {
            Err(Gap::Unrecognized) => basic_lfs_pointer(prefix, total).map(Plugin::MissingPayload),
            result => result.map(Plugin::ImageExtent),
        },
    }
}

pub fn main() {
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 1024\n",
        "ab".repeat(32)
    );
    let check = |stage| inspect(stage, Some(pointer.as_bytes()), Some(pointer.len() as u64));
    assert!(matches!(
        check(Stage::LfsIndex),
        Ok(Plugin::StoredPointer(_))
    ));
    assert!(matches!(
        check(Stage::Import),
        Ok(Plugin::MissingPayload(_))
    ));
}
