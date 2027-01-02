//! Shared discovery for trusted, loose project Content trees. Never open a path
//! from an export. Each consumer decides how to treat an incomplete header.
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::UnrealLinterConfig;
use lintpile_unreal::uasset::is_uasset_path;
pub use lintpile_unreal::uasset::PackageTable as View;
use std::{collections::BTreeSet, error::Error, fs, io::Read};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn arguments() -> Result<(View, usize, Vec<String>)> {
    let mut args = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().map_err(|_| "expected UTF-8 arguments"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let view = if args.first().is_some_and(|arg| arg == "--soft") {
        args.remove(0);
        View::Soft
    } else {
        View::Imports
    };
    let mut limit = UnrealLinterConfig::DEFAULT_HEADER_BYTES;
    if args.first().is_some_and(|arg| arg == "--max-header-bytes") {
        let value = args
            .get(1)
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=64 * 1024 * 1024).contains(n))
            .ok_or("expected --max-header-bytes in 1..=67108864")?;
        limit = value;
        args.drain(..2);
    }
    Ok((view, limit, args))
}

pub fn visit(
    root: &Utf8Path,
    view: View,
    limit: usize,
    mut observe: impl FnMut(String, &Utf8Path, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut names = BTreeSet::new();

    let mut pending = vec![root.to_owned()];
    let mut bytes = Vec::new();
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let path = Utf8PathBuf::try_from(item.path())?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if item.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err(format!("unexpected reparse point: {path:?}").into());
                }
            }
            let kind = item.file_type()?;
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if !kind.is_file() {
                return Err(format!("expected ordinary file or directory: {path:?}").into());
            }
            if !is_uasset_path(&path) {
                continue;
            }
            let relative = path.strip_prefix(root)?;
            let name = format!(
                "/Game/{}",
                relative.with_extension("").as_str().replace('\\', "/")
            );
            if !names.insert(name.to_lowercase()) {
                return Err(format!("ambiguous package: {name:?}").into());
            }
            read_table(fs::File::open(&path)?, view, limit, &mut bytes)?;
            observe(name, relative, &bytes)?;
        }
    }
    Ok(())
}

fn read_table(mut input: impl Read, view: View, limit: usize, bytes: &mut Vec<u8>) -> Result<()> {
    bytes.clear();
    let initial = limit.min(UnrealLinterConfig::DEFAULT_HEADER_BYTES);
    input
        .by_ref()
        .take(u64::try_from(initial)?)
        .read_to_end(bytes)?;
    if bytes.len() == initial
        && initial < limit
        && let Some(end) = view.extension(bytes, limit)
    {
        input
            .take(u64::try_from(end - initial)?)
            .read_to_end(bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_test_support::unreal::build_synthetic_ue5_uasset;
    use lintpile_unreal::uasset::parse_uasset_header;

    #[test]
    fn extra_budget_reads_only_the_missing_rows_without_consuming_the_tail() -> Result<()> {
        let first = UnrealLinterConfig::DEFAULT_HEADER_BYTES;
        let mut bytes = Vec::new();
        let padding = "x".repeat(1024);
        let mut names = vec![padding.as_str(); 512];
        names[0] = "/Game/B";
        let mut asset = build_synthetic_ue5_uasset("/Game/A", &names, &[(0, 0)]);
        let end = asset.len();
        asset.resize(first * 2, 0);
        for (cap, consumed) in [
            (first - 1, first - 1),
            (first, first),
            (end - 1, first),
            (end, end),
            (first * 2, end),
        ] {
            let mut input = asset.as_slice();
            read_table(&mut input, View::Imports, cap, &mut bytes)?;
            assert_eq!(asset.len() - input.len(), consumed);
            let h = parse_uasset_header(&bytes).map_err(|e| e.to_string())?;
            assert_eq!(h.import_table_complete, cap >= end);
            assert_eq!(h.imported_packages.contains("/Game/B"), cap >= end);
        }
        let mut small = build_synthetic_ue5_uasset("/Game/A", &["/Game/B"], &[(0, 0)]);
        small.resize(first * 2, 0);
        let mut consumed = 0;
        for file in std::iter::repeat_n(&small, 100).chain([&asset]) {
            let mut input = file.as_slice();
            read_table(&mut input, View::Imports, first * 2, &mut bytes)?;
            consumed += file.len() - input.len();
        }
        assert_eq!(consumed, 100 * first + end);
        read_table(&asset[..end - 1], View::Imports, end, &mut bytes)?;
        assert!(
            !parse_uasset_header(&bytes)
                .map_err(|e| e.to_string())?
                .import_table_complete
        );
        Ok(())
    }
}
