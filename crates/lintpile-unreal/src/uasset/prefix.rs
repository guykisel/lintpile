use super::{
    import_range, imports, soft, summary, HeaderParseError, Observation, PackageImports, Refusal,
    UnrealLinterConfig,
};

/// Which serialized dependency evidence the caller needs.
#[derive(Clone, Copy)]
pub enum PackageTable {
    Imports,
    Soft,
}

impl PackageTable {
    /// Exclusive end of a validated table span beyond the current prefix,
    /// only if it fits the caller's ceiling. This is a read hint, not evidence
    /// of completeness: always decode the resulting bytes, including on EOF.
    pub fn extension(self, prefix: &[u8], limit: usize) -> Option<usize> {
        let end = self.end(prefix)?;
        (prefix.len() < end && end <= limit).then_some(end)
    }

    fn end(self, prefix: &[u8]) -> Option<usize> {
        Some(match self {
            Self::Imports => {
                let (header, _, layout) = summary(prefix).ok()?;
                if header.import_count == 0 {
                    return None;
                }
                import_range(&header, layout)?.0.end
            }
            Self::Soft => soft::table(prefix).ok()??.range.end,
        })
    }
}

// The workspace provides whole prefixes, not an open stream. Never splice
// snapshots or cache a partial decode. Selected bytes bypass this path.
pub(super) fn observe_imports(
    limit: usize,
    reuse: Option<&PackageImports>,
    mut read: impl FnMut(usize) -> Option<Vec<u8>>,
) -> Option<Observation> {
    let initial = limit.min(UnrealLinterConfig::DEFAULT_HEADER_BYTES);
    let mut prefix = read(initial)?;
    if initial == limit || prefix.len() < initial {
        return Some(imports(&prefix, reuse));
    }
    let table_end = PackageTable::Imports.end(&prefix);
    if let Some(end) = table_end.filter(|&end| initial < end && end <= limit) {
        let extended = read(end)?;
        if !extended.starts_with(&prefix) {
            return None;
        }
        prefix = extended;
        if prefix.len() < end {
            return Some(imports(&prefix, reuse));
        }
    }
    let result = imports(&prefix, reuse);
    // Keep the previous explicit budget for unusual layouts (a late name
    // map or an exceptionally long summary) without guessing at their end.
    let retry = match &result {
        Err(Refusal::MissingNames) => table_end.is_some_and(|end| end <= prefix.len()),
        Err(Refusal::Invalid(HeaderParseError::Truncated(_))) => true,
        _ => false,
    };
    if retry && prefix.len() < limit {
        let full = read(limit)?;
        if !full.starts_with(&prefix) {
            return None;
        }
        return Some(imports(&full, reuse));
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_test_support::unreal::build_synthetic_ue5_uasset;

    const FIRST: usize = UnrealLinterConfig::DEFAULT_HEADER_BYTES;

    #[test]
    fn late_names_keep_the_explicit_workspace_budget() {
        let mut raw = build_synthetic_ue5_uasset("/Game/A", &["/Game/B"], &[(0, 0)]);
        let h = super::super::parse_uasset_header(&raw).unwrap();
        let names = raw[h.name_offset..h.import_offset].to_vec();
        raw.resize(FIRST + 1, 0);
        let offset = i32::try_from(raw.len()).unwrap();
        raw.extend(names);
        // UE5 1008: NameOffset precedes soft paths, localization, text,
        // exports and imports (nine words follow NameOffset).
        raw[h.name_offset - 40..h.name_offset - 36].copy_from_slice(&offset.to_le_bytes());
        let total = i32::try_from(raw.len()).unwrap();
        raw[28..32].copy_from_slice(&total.to_le_bytes());
        let mut requests = Vec::new();
        let result = observe_imports(raw.len(), None, |n| {
            requests.push(n);
            Some(raw[..n].to_vec())
        })
        .unwrap();
        assert!(result.is_ok_and(|row| row.imported_packages.contains("/Game/B")));
        assert_eq!(requests, [FIRST, raw.len()]);
    }

    #[test]
    fn companion_reads_stop_at_the_last_import_and_cache_only_that_snapshot() {
        let mut names = vec!["/Game/B", "/Game/C"];
        let padding = "n".repeat(1024);
        names.extend(std::iter::repeat_n(padding.as_str(), 512));
        let mut raw = build_synthetic_ue5_uasset("/Game/A", &names, &[(0, 0)]);
        let end = raw.len();
        raw.resize(end + 100, 0);
        let cache = PackageImports::default();
        for (limit, expected) in [
            (end - 1, vec![FIRST]),
            (end, vec![FIRST, end]),
            (raw.len(), vec![FIRST, end]),
        ] {
            let mut requests = Vec::new();
            let result = observe_imports(limit, Some(&cache), |n| {
                requests.push(n);
                Some(raw[..n].to_vec())
            })
            .unwrap();
            assert_eq!(requests, expected);
            assert_eq!(result.is_ok(), limit >= end);
        }
        let entries = cache.take_current();
        assert_eq!(entries.len(), 1);
        let cache = PackageImports::restore(entries);
        assert!(cache
            .observe(&raw[..end], || Err(()))
            .unwrap()
            .imported_packages
            .contains("/Game/B"));
        // Only change ObjectName in the extension; a short-prefix key would return B.
        raw[end - 20] = 1;
        let result = observe_imports(end, Some(&cache), |n| Some(raw[..n].to_vec())).unwrap();
        assert!(result.is_ok_and(|row| row.imported_packages == ["/Game/C".into()].into()));
        let result =
            observe_imports(end, Some(&cache), |n| Some(raw[..n.min(end - 1)].to_vec())).unwrap();
        assert!(matches!(result, Err(Refusal::Incomplete)));
        assert!(observe_imports(end, None, |n| {
            let mut bytes = raw[..n].to_vec();
            if n > FIRST {
                bytes[0] ^= 1;
            }
            Some(bytes)
        })
        .is_none());
    }
}
