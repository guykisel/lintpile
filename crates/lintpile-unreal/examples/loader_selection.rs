//! Explicit trusted files only; never open a path from a report.
use lintpile_core::FileContext;
use lintpile_unreal::cpp::loader_selection::{occurrences, trace, Scope};
use std::{
    error::Error,
    fs::File,
    io::{self, Read, Write},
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
    let [inputs @ .., editor, cook, engine, revision, target, invocation] = args.as_slice() else {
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
    let editor = read(editor, 64 << 20)?;
    let cook = read(cook, 64 << 20)?;
    let mut out = io::stdout().lock();
    match inputs {
        [mode, paths @ ..] if mode == "--all" => {
            let mut remaining: u64 = 64 << 20;
            let files = paths
                .iter()
                .map(|path| {
                    let file = read(path, remaining.min(8 << 20))?;
                    remaining -= u64::try_from(file.bytes.len())?;
                    Ok(file)
                })
                .collect::<Result<Vec<_>>>()?;
            let evidence = occurrences(&files)?;
            drop(files);
            let reviews = evidence.reviews(scope.clone(), &editor, &cook)?;
            serde_json::to_writer(
                &mut out,
                &serde_json::json!({"scope":scope,"sources":evidence.sources(),"unresolved":evidence.unresolved(),"roots":evidence.roots().len()}),
            )?;
            writeln!(out)?;
            for review in reviews {
                serde_json::to_writer(&mut out, &review)?;
                writeln!(out)?;
            }
        }
        [cpp, root] => {
            let report = trace(&read(cpp, 8 << 20)?, root, scope, &editor, &cook)?;
            serde_json::to_writer_pretty(out, &report)?;
        }
        _ => return Err("expected CPP PACKAGE or --all CPP... before reports and pins".into()),
    }
    Ok(())
}
