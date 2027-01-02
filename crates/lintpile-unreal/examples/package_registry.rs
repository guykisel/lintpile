//! Compare trusted loose assets and an editor package export without an engine.
mod support;
use camino::Utf8Path;
use lintpile_unreal::uasset::registry::{compare, Header};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
};

const LIMIT: u64 = 64 * 1024 * 1024;

fn main() -> support::Result<()> {
    let (view, limit, args) = support::arguments()?;
    let [content, export, engine, revision] = args.as_slice() else {
        return Err(
            "expected [--soft] [--max-header-bytes N] CONTENT EDITOR_JSON ENGINE REVISION".into(),
        );
    };
    let mut json = Vec::new();
    let bytes = fs::File::open(export)?
        .take(LIMIT + 1)
        .read_to_end(&mut json)?;
    if u64::try_from(bytes)? > LIMIT {
        return Err("registry export exceeds 64 MiB".into());
    }
    let mut headers = BTreeMap::new();
    support::visit(Utf8Path::new(content), view, limit, |name, _, bytes| {
        let header = match view {
            support::View::Imports => Header::from_prefix(bytes),
            support::View::Soft => Header::from_soft_prefix(bytes),
        };
        headers.insert(name, header);
        Ok(())
    })?;
    let report = compare(engine, revision, headers, &json)?;
    match view {
        support::View::Imports => serde_json::to_writer_pretty(io::stdout().lock(), &report)?,
        support::View::Soft => {
            #[derive(serde::Serialize)]
            struct SoftReport<'a> {
                evidence: &'static str,
                #[serde(flatten)]
                comparison: &'a lintpile_unreal::uasset::registry::Comparison,
            }
            serde_json::to_writer_pretty(
                io::stdout().lock(),
                &SoftReport {
                    evidence: "soft_package_references",
                    comparison: &report,
                },
            )?;
        }
    }
    if report.compared.is_empty() {
        return Err("no paired sources".into());
    }
    Ok(())
}
