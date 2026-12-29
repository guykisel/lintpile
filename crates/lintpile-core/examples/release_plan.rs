//! Example native pass for ordered `action artifact` records, one per line.
use lintpile_core::protocol::{Rule as Protocol, Step, Violation};
use lintpile_core::{
    FileContext, LintpileConfig, Rule, RuleContext, RuleMetadata, Severity, Span, WorkspaceAnalysis,
};

enum Build {
    Change,
    Verify,
    Publish,
}
enum Revision {
    Dirty,
    Verified,
}

const RELEASE: Protocol<Revision, Build, &'static str> = Protocol {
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

pub fn release_rule() -> Rule<FileContext> {
    Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/unverified-release",
            "Unverified release",
            "Verify each artifact after its latest change",
            Severity::Error,
        ),
        check_plan,
    )
}

fn report(ctx: &FileContext, out: &mut RuleContext<'_>, hit: &Violation<&str, Span, &str>) {
    let mut finding = out.report(ctx.location(hit.at), format!("{}: {}", hit.key, hit.reason));
    if let Some(prior) = hit.previous {
        finding.related(ctx.location(prior), "latest change");
    }
}

/// An unknown action affects only the named artifact. A malformed record
/// ends the known prefix. Neither case establishes a verified plan.
fn check_plan(ctx: &FileContext, out: &mut RuleContext<'_>) {
    let mut plan = RELEASE.start();
    let Some(source) = ctx.source() else {
        out.incomplete();
        return;
    };
    for line in source.lines() {
        let mut fields = line.text().split_whitespace();
        let (Some(action), Some(key), None) = (fields.next(), fields.next(), fields.next()) else {
            out.incomplete();
            return;
        };
        let event = match action {
            "change" => Build::Change,
            "verify" => Build::Verify,
            "publish" => Build::Publish,
            _ => {
                out.incomplete();
                plan.invalidate(key);
                continue;
            }
        };
        let at = line.span();
        if let Some(hit) = plan.observe(key, event, at) {
            report(ctx, out, &hit);
        }
    }
    for hit in plan.finish() {
        report(ctx, out, &hit);
    }
}

pub fn check(ctx: &FileContext) -> WorkspaceAnalysis {
    let mut result = WorkspaceAnalysis::default();
    release_rule().evaluate(&LintpileConfig::default(), || Some(ctx), &mut result);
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
