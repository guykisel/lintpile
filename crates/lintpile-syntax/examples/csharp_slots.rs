//! Two opt-in project policies on the same resolved C# array writes.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    provider::Provider, LintpileConfig, Location, Rule, RuleMetadata, Severity, Span,
    WorkspaceAnalysis,
};
use lintpile_syntax::csharp_slots::{
    analyze, Contract, Destination, Elements, Getter, Path, Report,
};

pub const SOURCE: &str = "class Paint {
    void Lost(Mesh m, int i, Point next) { m.vertices[i] = next; }
    void Saved(Mesh m, int i, Point next) { var a=m.vertices; a[i]=next; m.vertices=a; }
    void Scratch(Mesh m, int i, Point next) { var a=m.vertices; a[i]=next; }
    void Live(Buffer b, int i, Point next) { b.vertices[i]=next; }
    void Replace(Renderer r, Material next) { r.sharedMaterials[0] = next; }
    void Edit(Renderer r, int tint) { r.sharedMaterials[0].tint = tint; }
}";

// Only for this closed fixture. Mesh returns detached arrays of structs,
// Renderer shallow copies of references and Buffer a writable live array.
// Real adapters must verify the symbols, target version and effect contracts.
pub fn fixture(path: &Path<'_>) -> Option<Contract> {
    let ty = path.parameter.field("type")?;
    let (getter, elements) = match (ty.text().as_ref(), path.member.text().as_ref()) {
        ("Mesh", "vertices") => (Getter::Snapshot, Elements::Inline),
        ("Renderer", "sharedMaterials") => (Getter::Snapshot, Elements::References),
        ("Buffer", "vertices") => (Getter::Live, Elements::Inline),
        _ => return None,
    };
    Some(Contract { getter, elements })
}

type Writes<'a> = Provider<'a, Vec<Report<'a>>>;
fn at(s: Span) -> Location {
    Location::file("Paint.cs").with_span(s, None)
}

fn policies<'a>() -> [Rule<Writes<'a>>; 2] {
    let lost = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/discarded-store",
            "Discarded store",
            "Check direct writes into detached array results",
            Severity::Warning,
        ),
        |writes: &Writes, out| {
            let Some(facts) = out.request(writes) else {
                return;
            };
            for method in &facts.value {
                for hit in &method.stores {
                    if hit.direct && hit.destination == Destination::Snapshot && !hit.reaches {
                        out.report(at(hit.expression), "Store only changes a discarded copy")
                            .related(at(hit.getter), "Detached array returned here");
                    }
                }
            }
        },
    );
    // Separate policy: this project requires review for shared item edits.
    let shared = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/shared-edit",
            "Shared item edit",
            "Review changes to shared items",
            Severity::Info,
        ),
        |writes: &Writes, out| {
            let Some(facts) = out.request(writes) else {
                return;
            };
            for method in &facts.value {
                for hit in &method.stores {
                    if hit.destination == Destination::Referent && hit.reaches {
                        out.report(at(hit.expression), "Review edit to the shared item");
                    }
                }
            }
        },
    );
    [lost, shared]
}

pub fn check(
    source: &str,
    mut contract: impl FnMut(&Path<'_>) -> Option<Contract>,
) -> WorkspaceAnalysis {
    let tree = SupportLang::CSharp.ast_grep(source);
    let writes = Provider::new(|inputs| {
        let root = tree.root();
        if root.get_inner_node().has_error() {
            return None;
        }
        let mut facts = Vec::new();
        for method in root.dfs().filter(|n| n.kind() == "method_declaration") {
            if let Some(hit) = analyze(&method, &mut contract) {
                facts.push(hit);
            } else {
                inputs.incomplete();
            }
        }
        Some(facts)
    });
    let mut out = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &policies(),
        &LintpileConfig::default(),
        || Some(&writes),
        &mut out,
    );
    out
}

#[cfg(not(test))]
fn main() -> Result<(), &'static str> {
    let output = check(SOURCE, fixture);
    assert_eq!(output.inventory, lintpile_core::Inventory::Complete);
    assert_eq!(output.diagnostics.len(), 3);
    for hit in output.diagnostics {
        let span = hit.location.span.ok_or("missing store span")?;
        println!("{}: {}", hit.rule_id, &SOURCE[span.start..span.end]);
    }
    Ok(())
}
