//! File-local passes grouped by the evidence their callbacks can consume.
mod declaration;
pub(super) mod encoding;
pub(super) mod metadata;
pub(super) mod text;

use declaration::{Report, Rule};
