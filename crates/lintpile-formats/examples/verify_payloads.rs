//! Private stdin adapter for the release inventory job. Never echo paths, digests or input errors.
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::process::ExitCode;

use lintpile_formats::payload::{compare, Identity, Observation, Outcome, Requirement, Scope};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    target: String,
    revision: String,
    required: Vec<String>,
    optional: Vec<String>,
    record: Record,
    actual: Vec<(String, Measurement)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    target: String,
    revision: String,
    files: Vec<Reference>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Reference {
    Bytes {
        path: String,
        size: u64,
        sha256: String,
    },
    Lfs {
        path: String,
        pointer: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Measurement {
    Complete { size: u64, sha256: String },
    BudgetExceeded,
    Unavailable,
}

fn check(input: &Request) -> Option<ExitCode> {
    let record = &input.record;
    let mut expected = Vec::new();
    for entry in &record.files {
        let (path, id) = match entry {
            Reference::Bytes { path, size, sha256 } => (path, Identity::new(*size, sha256)?),
            Reference::Lfs { path, pointer } => {
                (path, Identity::from_pointer(pointer.as_bytes()).ok()?)
            }
        };
        expected.push((path.as_str(), id));
    }
    let mut observed = Vec::new();
    for (path, measurement) in &input.actual {
        let value = match measurement {
            Measurement::Complete { size, sha256 } => {
                Observation::Complete(Identity::new(*size, sha256)?)
            }
            Measurement::BudgetExceeded => Observation::BudgetExceeded,
            Measurement::Unavailable => Observation::Unavailable,
        };
        observed.push((path.as_str(), value));
    }
    let policy = input
        .required
        .iter()
        .map(|p| (p.as_str(), Requirement::Required))
        .chain(
            input
                .optional
                .iter()
                .map(|p| (p.as_str(), Requirement::Optional)),
        );
    let outcomes = compare(
        Scope {
            target: &input.target,
            revision: &input.revision,
        },
        Scope {
            target: &record.target,
            revision: &record.revision,
        },
        policy,
        expected,
        observed,
    )
    .ok()?;
    let mut counts = BTreeMap::new();
    let mut status = 0;
    for outcome in outcomes.values() {
        status = status.max(match outcome {
            Outcome::Verified | Outcome::OmittedOptional => 0,
            Outcome::MissingRequired
            | Outcome::Unexpected
            | Outcome::WrongSize
            | Outcome::WrongDigest => 1,
            Outcome::UnknownReference | Outcome::BudgetExceeded | Outcome::Unavailable => 2,
        });
        *counts.entry(format!("{outcome:?}")).or_insert(0_usize) += 1;
    }
    println!("lintpile.payload.v1 status={status}");
    for (name, count) in counts {
        println!("{name}={count}");
    }
    Some(ExitCode::from(status))
}

fn main() -> ExitCode {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    if io::stdin().take(LIMIT + 1).read_to_end(&mut bytes).is_ok()
        && bytes.len() as u64 <= LIMIT
        && let Ok(input) = serde_json::from_slice(&bytes)
        && let Some(status) = check(&input)
    {
        return status;
    }
    eprintln!("Payload comparison unverified: invalid input or scope");
    ExitCode::from(2)
}
