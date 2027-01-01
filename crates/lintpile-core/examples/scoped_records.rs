//! Supplied track metadata and normalized validation steps. No media probing
//! or workflow execution. The adapter owns scope and occurrence identity.
use lintpile_core::{
    condition::and,
    coverage::Coverage::{self, Covered, Missing, Unknown},
    records::{inspect, Records},
    Inventory, Location,
};

pub struct Track {
    pub release: u32,
    pub id: u32,
    pub french: bool,
    pub channels: Option<u8>,
    pub rate: Option<u32>,
    pub site: Location,
}

fn required<T: Eq + Copy>(value: Option<T>, expected: T) -> Coverage<()> {
    match value {
        Some(actual) if actual == expected => Covered(()),
        Some(_) => Missing(()),
        None => Unknown,
    }
}

/// A release must have a French stereo 48 kHz track. Other tracks are legal.
pub fn tracks(
    release: u32,
    inventory: Inventory,
    rows: &[Track],
) -> Records<u32, &Location, &Location> {
    let format = and(
        |t: &Track| required(t.channels, 2),
        |t| required(t.rate, 48_000),
    );
    let conforms = and(|t: &Track| required(Some(t.french), true), format);
    inspect(
        &release,
        inventory,
        rows.iter().map(|t| (t.release, t.id, t)),
        |track| match conforms(track) {
            Covered(_) => Covered(&track.site),
            Missing(()) => Missing(&track.site),
            Unknown => Unknown,
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    pub head: &'static str,
    pub run: u64,
    pub number: u32,
}

pub struct Step {
    pub attempt: Attempt,
    pub target: &'static str,
    pub name: &'static str,
    pub success: Option<bool>,
    pub job: u64,
}

/// One job per target, one occurrence per required step. Repeated steps
/// are ambiguous even if both passed. Validate page and job identity first.
pub fn validation<'a>(
    attempt: Attempt,
    target: &str,
    name: &str,
    steps: &'a [Step],
) -> Coverage<&'a Step> {
    let evidence = inspect(
        &(attempt, target, name),
        Inventory::Complete,
        steps
            .iter()
            .map(|s| ((s.attempt, s.target, s.name), s.job, s)),
        Covered::<_, ()>,
    );
    // Require a unique occurrence before checking success, not a unique pass.
    let Covered(hit) = evidence.exactly_one() else {
        return Unknown;
    };
    match hit.evidence.success {
        Some(true) => Covered(hit.evidence),
        Some(false) => Missing(()),
        None => Unknown,
    }
}

#[cfg(not(test))]
fn main() {
    let row = Track {
        release: 1,
        id: 7,
        french: true,
        channels: Some(2),
        rate: Some(48_000),
        site: Location::file("intro"),
    };
    println!("{:?}", tracks(1, Inventory::Complete, &[row]).any());
    let attempt = Attempt {
        head: "sample",
        run: 1,
        number: 2,
    };
    let step = Step {
        attempt,
        target: "windows",
        name: "fixtures",
        success: Some(true),
        job: 42,
    };
    if let Covered(hit) = validation(attempt, "windows", "fixtures", &[step]) {
        println!("Validated by job {}", hit.job);
    }
}
