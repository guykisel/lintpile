//! Keep the process-wide subscriber out of other tests.
use std::fs;

use anyhow::Result;
use camino::Utf8PathBuf;
use lintpile_telemetry::init_tracing;
use tracing_subscriber::util::SubscriberInitExt;

#[test]
fn host_subscriber_allows_logging_but_not_an_explicit_trace() -> Result<()> {
    tracing_subscriber::registry().try_init()?;
    let _logging = init_tracing(false, None)?;

    let dir = Utf8PathBuf::try_from(std::env::temp_dir())?
        .join(format!("lintpile-trace-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let error = init_tracing(false, Some(&dir.join("trace.json"))).err();
    fs::remove_dir_all(dir)?;
    assert!(error.is_some_and(|e| e.to_string().contains("trace subscriber")));
    Ok(())
}
