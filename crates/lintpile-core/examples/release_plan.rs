//! Example native pass for ordered `action artifact` records, one per line.
use lintpile_core::protocol::{Rule, Step, Violation};
use lintpile_core::{Diagnostic, FileContext, Inventory, Severity, Span, WorkspaceAnalysis};

enum Build {
    Change,
    Verify,
    Publish,
}
enum Revision {
    Dirty,
    Verified,
}

const RELEASE: Rule<Revision, Build, &'static str> = Rule {
    transition: |state, event| match event {
        Build::Change => Step::Enter(Revision::Dirty),
        Build::Verify => Step::Enter(Revision::Verified),
        Build::Publish => match state {
            Some(Revision::Verified) => Step::Stay,
            Some(Revision::Dirty) => Step::Reject("verify again after changes"),
            None => Step::Reject("verify before publishing"),
        },
    },
    unfinished: |_| None,
};

fn report(ctx: &FileContext, hit: &Violation<&str, Span, &str>) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        "studio/unverified-release",
        "studio",
        Severity::Error,
        format!("{}: {}", hit.key, hit.reason),
        ctx.location(hit.at),
    );
    if let Some(prior) = hit.previous {
        diagnostic = diagnostic.with_related(ctx.location(prior), "latest change");
    }
    diagnostic
}

/// An unknown action affects only the named artifact. A malformed record
/// ends the known prefix. Neither case establishes a verified plan.
pub fn check(ctx: &FileContext) -> WorkspaceAnalysis {
    let mut plan = RELEASE.start();
    let mut result = WorkspaceAnalysis::default();
    let Some(text) = ctx.text() else {
        result.inventory = Inventory::Partial;
        return result;
    };
    let mut offset = 0;
    for record in text.split_inclusive('\n') {
        let start = offset;
        offset += record.len();
        let mut fields = record.split_whitespace();
        let (Some(action), Some(key), None) = (fields.next(), fields.next(), fields.next()) else {
            result.inventory = Inventory::Partial;
            return result;
        };
        let event = match action {
            "change" => Build::Change,
            "verify" => Build::Verify,
            "publish" => Build::Publish,
            _ => {
                result.inventory = Inventory::Partial;
                plan.invalidate(key);
                continue;
            }
        };
        let at = Span::new(start, start + record.trim_end().len());
        if let Some(hit) = plan.observe(key, event, at) {
            result.diagnostics.push(report(ctx, &hit));
        }
    }
    result
        .diagnostics
        .extend(plan.finish().map(|hit| report(ctx, &hit)));
    result
}

#[cfg(not(test))]
fn main() {
    let ctx = FileContext::from_bytes(
        "plan".into(),
        "plan".into(),
        b"verify game\nchange game\npublish game".to_vec(),
    );
    for hit in check(&ctx).diagnostics {
        println!("{}", hit.message);
    }
}
