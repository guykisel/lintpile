use super::{
    parse_name_map, read_bounded_count, read_nonneg_offset, registry::HeaderGap, summary, NameRef,
    PackageReader, MAX_IMPORT_COUNT, MAX_NUMBERED_IMPORT_BYTES,
};
use std::collections::BTreeSet;

/// Saved soft package names, not the separate soft object path list. An empty
/// set requires an observed zero count. Never publish a partially decoded list.
pub fn soft_package_references(bytes: &[u8]) -> Result<BTreeSet<String>, HeaderGap> {
    let Some(table) = table(bytes)? else {
        return Ok(BTreeSet::new());
    };
    let rows = bytes
        .get(table.range.clone())
        .ok_or(HeaderGap::Incomplete)?;
    let stems = parse_name_map(
        &bytes[..table.range.start],
        table.endian,
        &table.header,
        table.layout,
    );
    if stems.len() != table.header.name_count {
        return Err(HeaderGap::Incomplete);
    }
    let mut rows = PackageReader::new(rows, table.endian);
    let mut names = BTreeSet::new();
    let count = table.range.len() / 8;
    let mut remaining = MAX_NUMBERED_IMPORT_BYTES;
    for _ in 0..count {
        let reference = rows.read::<NameRef>("SoftPackageReference")?;
        let number = u32::try_from(reference.number).map_err(|_| HeaderGap::Invalid)?;
        let stem = reference.stem(&stems).ok_or(HeaderGap::Invalid)?;
        // Charge repeated bare names too: the same long stem could otherwise
        // force a full allocation and validation on every eight-byte row.
        if number == 0 {
            remaining = remaining
                .checked_sub(stem.len())
                .ok_or(HeaderGap::Incomplete)?;
        }
        let name = NameRef::package(stem, number, &mut remaining).ok_or(HeaderGap::Incomplete)?;
        if !super::registry::saved_package(&name) {
            return Err(HeaderGap::Invalid);
        }
        names.insert(name);
    }
    Ok(names)
}

pub(super) struct Table {
    header: super::UAssetHeader,
    endian: super::Endian,
    layout: super::PackageLayout,
    pub(super) range: std::ops::Range<usize>,
}

pub(super) fn table(bytes: &[u8]) -> Result<Option<Table>, HeaderGap> {
    let (header, mut cur, layout) = summary(bytes)?;
    let skip = layout.before_depends().ok_or(HeaderGap::Unsupported)?;
    cur.read_bytes(skip, "CellTablesAndMetadata")?;
    let depends = read_nonneg_offset(&mut cur, "DependsOffset")?;
    let count = read_bounded_count(&mut cur, "SoftPackageReferencesCount", MAX_IMPORT_COUNT)?;
    let start = read_nonneg_offset(&mut cur, "SoftPackageReferencesOffset")?;
    let searchable = read_nonneg_offset(&mut cur, "SearchableNamesOffset")?;
    let total = usize::try_from(header.total_header_size).map_err(|_| HeaderGap::Invalid)?;
    // The summary cursor starts after the four-byte package tag. Don't read
    // a short summary's name bytes as an apparently successful empty table.
    let consumed = bytes.len() - cur.input.get_ref().len()
        + usize::try_from(cur.input.position()).map_err(|_| HeaderGap::Invalid)?;
    if consumed > total
        || start > total
        || (header.name_count != 0 && header.name_offset < consumed)
    {
        return Err(HeaderGap::Invalid);
    }
    if count == 0 {
        return Ok(None);
    }
    // Two signed 32-bit words per FName. Check the range before decoding.
    let end = count
        .checked_mul(8)
        .and_then(|size| start.checked_add(size))
        .ok_or(HeaderGap::Invalid)?;
    // A plausible (index, number) at the start of an import is not a
    // soft reference. Reject overlap even without a DependsMap.
    if header.import_count != 0 {
        let width = layout.import_stride().ok_or(HeaderGap::Unsupported)?;
        let imports_end = header
            .import_offset
            .checked_add(header.import_count * width)
            .ok_or(HeaderGap::Invalid)?;
        if header.import_offset < end && start < imports_end {
            return Err(HeaderGap::Invalid);
        }
    }
    if start <= header.name_offset
        || start < consumed
        || start < depends
        || end > total
        || (searchable != 0 && end > searchable)
    {
        return Err(HeaderGap::Invalid);
    }
    Ok(Some(Table {
        header,
        endian: cur.endian,
        layout,
        range: start..end,
    }))
}
