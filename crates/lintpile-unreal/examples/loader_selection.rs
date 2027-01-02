//! Explicit trusted files only; never open a path from a report.
use lintpile_core::FileContext;
use lintpile_unreal::cpp::loader_selection::{trace, Scope};
use std::{
    error::Error,
    fs::File,
    io::{self, Read},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn read(path: &str, limit: u64) -> Result<FileContext> {
    let mut bytes = Vec::new();
    let size = File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if u64::try_from(size)? > limit {
        return Err(format!("input exceeds {limit} bytes: {path}").into());
    }
    Ok(FileContext::from_bytes(path.into(), path.into(), bytes))
}

fn main() -> Result<()> {
    let args = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "expected UTF-8 arguments"))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let [cpp, root, editor, cook, engine, revision, target, invocation] = args.as_slice() else {
        return Err(
            "expected CPP PACKAGE EDITOR_JSON COOK_JSON ENGINE REVISION TARGET INVOCATION".into(),
        );
    };
    let scope = Scope {
        engine: engine.clone(),
        revision: revision.clone(),
        target: target.clone(),
        invocation: invocation.clone(),
    };
    let report = trace(
        &read(cpp, 8 << 20)?,
        root,
        scope,
        &read(editor, 64 << 20)?,
        &read(cook, 64 << 20)?,
    )?;
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    Ok(())
}
