//! Unreal inputs shared with file and architecture checks without linking rule packs.
#[cfg(feature = "build")]
pub mod build_cs;
pub mod localization;
#[cfg(feature = "build")]
pub mod plugin;
