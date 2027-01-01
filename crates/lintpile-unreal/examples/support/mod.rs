//! Shared discovery for trusted, loose project Content trees. Never open a path
//! from an export. Each consumer decides how to treat an incomplete header.
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::UnrealLinterConfig;
use lintpile_unreal::uasset::is_uasset_path;
use std::{collections::BTreeSet, error::Error, fs, io::Read};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy)]
pub enum View {
    Imports,
    Soft,
}

pub fn arguments() -> Result<(View, Vec<String>)> {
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
    Ok((view, args))
}

pub fn visit(
    root: &Utf8Path,
    mut observe: impl FnMut(String, &Utf8Path, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut names = BTreeSet::new();
    let limit = u64::try_from(UnrealLinterConfig::default().uasset_max_header_read_bytes)?;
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
            bytes.clear();
            fs::File::open(&path)?.take(limit).read_to_end(&mut bytes)?;
            observe(name, relative, &bytes)?;
        }
    }
    Ok(())
}
