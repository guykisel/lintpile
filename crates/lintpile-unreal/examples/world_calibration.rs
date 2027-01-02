//! Check discovery against two forced rescans over an identical pinned inventory.
use lintpile_unreal::uasset::registry::calibration::compare;
use std::{
    error::Error,
    fs::File,
    io::{self, Read},
    process::ExitCode,
};

fn main() -> Result<ExitCode, Box<dyn Error>> {
    const LIMIT: u64 = 64 << 20;
    let args = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "expected UTF-8 arguments"))
        .collect::<Result<Vec<_>, _>>()?;
    let [path, engine, revision] = args.as_slice() else {
        return Err("expected CAPTURE_JSON ENGINE REVISION".into());
    };
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len())? > LIMIT {
        return Err("capture exceeds 64 MiB".into());
    }
    let report = compare(engine, revision, &bytes)?;
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    Ok(if report.stable() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
