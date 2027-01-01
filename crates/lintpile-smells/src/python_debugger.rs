//! Resolve a small set of Python call targets without loading project modules.
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, RuleCategory, RuleMetadata, Severity, Span,
};
use std::collections::HashSet;

use super::LINTER_NAME;
use lintpile_syntax::{
    python_bindings::{field_is, Binding, Bindings},
    SyntaxNode as Py,
};

const ID: &str = "smells/python-debugger-call";

pub(super) fn metadata() -> RuleMetadata {
    RuleMetadata {
        id: ID.into(),
        linter: LINTER_NAME.into(),
        name: "Python debugger calls".into(),
        description:
            "Calls to Python debugger hooks or stable debugger aliases can stall unattended tools."
                .into(),
        default_severity: Severity::Warning,
        confidence: Confidence::Medium,
        category: RuleCategory::Smell,
        fixable: false,
        tags: vec!["lang:Python".into(), "debugger".into()],
        requires: std::collections::BTreeMap::new(),
        maturity: lintpile_core::RuleMaturity::Preview,
        docs_url: Some("https://github.com/guykisel/lintpile/blob/main/docs/linter-corpus.md#2-compare-an-annotated-behavior".into()),
    }
}

// A test may replace a hook through another module alias. Only a
// direct callee or simple assignment RHS is a known member read.
fn uncertain_member(node: &Py<'_>) -> Option<String> {
    let parent = node.parent()?;
    if parent.kind() == "call" && field_is(&parent, "function", node)
        || parent.kind() == "assignment" && field_is(&parent, "right", node)
    {
        return None;
    }
    Some(node.field("attribute")?.text().into_owned())
}

fn target<'a>(bindings: &Bindings<'a>, expr: &Py<'a>, allow_alias: bool) -> Option<String> {
    if expr.kind() == "attribute" {
        let object = expr.field("object")?;
        if object.kind() != "identifier" {
            return None;
        }
        let module = target(bindings, &object, false)?;
        return Some(format!("{module}.{}", expr.field("attribute")?.text()));
    }
    match bindings.lookup(expr) {
        Binding::Import(id) => imported(&id, expr.range().start),
        Binding::Assignment(id) if allow_alias => {
            let assignment = id.parent()?;
            if direct_statement(&assignment.parent()?)
                && assignment.range().end <= expr.range().start
            {
                return target(bindings, &assignment.field("right")?, false);
            }
            None
        }
        Binding::NotFound if expr.text() == "breakpoint" => Some("builtins.breakpoint".into()),
        Binding::Assignment(_)
        | Binding::Parameter(_)
        | Binding::LoopTarget(_)
        | Binding::NotFound
        | Binding::Unknown => None,
    }
}

fn direct_statement(statement: &Py<'_>) -> bool {
    statement.parent().is_some_and(|p| {
        p.kind() == "module"
            || (p.kind() == "block"
                && p.parent()
                    .is_some_and(|f| f.kind() == "function_definition"))
    })
}

fn imported(id: &Py<'_>, before: usize) -> Option<String> {
    let item = id.parent()?;
    let original = match item.kind().as_ref() {
        "aliased_import" if field_is(&item, "alias", id) => item.field("name")?,
        "dotted_name" if item.text() == id.text() => item.clone(),
        _ => return None,
    };
    let statement = item.parent()?;
    if !direct_statement(&statement) || statement.range().end > before {
        return None;
    }
    match statement.kind().as_ref() {
        "import_statement" if !original.text().contains('.') => Some(original.text().into_owned()),
        "import_from_statement" if !field_is(&statement, "module_name", &item) => Some(format!(
            "{}.{}",
            statement.field("module_name")?.text(),
            original.text()
        )),
        _ => None,
    }
}

// rule-source: smells/python-debugger-call tree
pub(super) fn check(ctx: &FileContext, root: &Py<'_>, out: &mut Vec<Diagnostic>) {
    let Some(bindings) = Bindings::collect(root) else {
        return;
    };
    // Later member writes can invalidate earlier candidates. Keep the
    // debugger-specific member policy here, off the shared binding path.
    let mut uncertain_members = HashSet::new();
    let mut candidates = Vec::new();
    for node in root.dfs() {
        if node.kind() == "attribute"
            && let Some(name) = uncertain_member(&node)
        {
            uncertain_members.insert(name);
        }
        if node.kind() != "call" {
            continue;
        }
        let Some(callee) = node.field("function") else {
            continue;
        };
        // The existing YAML rule owns direct breakpoint() calls.
        if callee.kind() == "identifier" && callee.text() == "breakpoint" {
            continue;
        }
        let Some(target) = target(&bindings, &callee, true) else {
            continue;
        };
        if !matches!(
            target.as_str(),
            "pdb.set_trace"
                | "sys.breakpointhook"
                | "sys.__breakpointhook__"
                | "builtins.breakpoint"
        ) {
            continue;
        }
        candidates.push((node, target));
    }
    for (call, target) in candidates {
        if target
            .rsplit_once('.')
            .is_some_and(|(_, member)| uncertain_members.contains(member))
        {
            continue;
        }
        let range = call.range();
        let loc = ctx.location(Span::new(range.start, range.end));
        out.push(
            Diagnostic::new(
                ID,
                LINTER_NAME,
                Severity::Warning,
                format!("Call to `{target}` can pause an unattended Python tool"),
                loc,
            )
            .with_confidence(Confidence::Medium)
            .with_category(RuleCategory::Smell)
            .with_context_fingerprint(&call.text())
            .with_hint(Hint::new(
                "Remove the debugging call or guard it behind an explicit interactive mode.",
            )),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::SmellsLinter;
    use camino::Utf8Path;
    use lintpile_core::{Linter, LintpileConfig};

    fn calls(linter: &SmellsLinter, text: &str) -> Vec<String> {
        let ctx = FileContext::from_bytes(
            "build.py".into(),
            "build.py".into(),
            text.as_bytes().to_vec(),
        );
        let cfg = LintpileConfig::default();
        let hits = linter.check_file(&ctx, &cfg);
        assert_eq!(
            Some(&hits),
            linter.check_file_unfiltered(&ctx, &cfg).as_ref()
        );
        hits.into_iter()
            .filter(|d| matches!(d.rule_id.as_str(), ID | "smells/python-breakpoint"))
            .map(|d| {
                assert!(d.fix.is_none());
                let span = d.location.span.unwrap();
                let call = &text[span.start..span.end];
                assert_eq!(
                    d.rule_id,
                    if call == "breakpoint()" {
                        "smells/python-breakpoint"
                    } else {
                        ID
                    }
                );
                call.to_owned()
            })
            .collect()
    }

    #[test]
    fn resolves_imports_and_one_stable_alias_at_the_call() {
        let load =
            |enabled| SmellsLinter::load_with_builtins(Utf8Path::new("."), enabled, &[]).unwrap();
        let linter = load(true);
        let source = "# café\r\nimport sys, pdb as p\r\nfrom pdb import set_trace as stop\r\np.set_trace()\r\nsys.breakpointhook()\r\nstop( )\r\nb = breakpoint\r\nb()\r\nbreakpoint()\r\n";
        assert_eq!(
            calls(&linter, source),
            [
                "p.set_trace()",
                "sys.breakpointhook()",
                "stop( )",
                "b()",
                "breakpoint()"
            ]
        );
        assert_eq!(calls(&load(false), source), Vec::<String>::new());
        assert_eq!(
            calls(&linter, "import builtins as bi\nbi.breakpoint()\n"),
            ["bi.breakpoint()"]
        );
        assert_eq!(
            calls(&linter, "from sys import breakpointhook\nbreakpointhook()"),
            ["breakpointhook()"]
        );
        assert_eq!(
            calls(&linter, "import pdb\npdb.set_trace()\n"),
            ["pdb.set_trace()"]
        );
        assert_eq!(
            calls(
                &linter,
                "import pdb\nprint(locals(), globals()[key])\npdb.set_trace()"
            ),
            ["pdb.set_trace()"]
        );
        let nested = "import pdb\ndef build():\n    pause = pdb.set_trace\n    pause()\ndef other(pdb):\n    pdb.set_trace()\n";
        assert_eq!(calls(&linter, nested), ["pause()"]);
        assert_eq!(
            calls(
                &linter,
                "def build():\n    from sys import __breakpointhook__ as hook\n    hook()\n"
            ),
            ["hook()"]
        );
    }

    #[test]
    fn loop_aliases_shadow_in_bodies_but_not_first_iterables_or_following_calls() {
        let linter = SmellsLinter::load_with_builtins(Utf8Path::new("."), true, &[]).unwrap();
        for (open, close) in [("[", "]"), ("{", "}"), ("{0: ", "}"), ("(", ")")] {
            for (body, expected) in [
                ("stop() for t in (int,)", vec!["stop()", "stop( )"]),
                ("stop() for stop in (int,)", vec!["stop( )"]),
                ("0 for stop in (stop(),)", vec!["stop()", "stop( )"]),
                ("0 for stop in (int,) for t in (stop(),)", vec!["stop( )"]),
                ("0 for stop in (int,) if stop()", vec!["stop( )"]),
                ("(stop := int) for t in ()", vec![]),
                ("(stop := int) for t in (0,)", vec![]),
            ] {
                let source =
                    format!("from pdb import set_trace as stop\n{open}{body}{close}\nstop( )\n");
                assert_eq!(calls(&linter, &source), expected, "{source}");
            }
        }
    }

    #[test]
    fn uncertain_or_non_debugger_bindings_are_not_stops() {
        let linter = SmellsLinter::load_with_builtins(Utf8Path::new("."), true, &[]).unwrap();
        for source in [
            "import pdb\ndef change():\n    global pdb\n    pdb = fake\npdb.set_trace()",
            "import pdb\nclass pdb:\n    pass\npdb.set_trace()",
            "import pdb.set_trace as stop\nstop()",
            "import pdb\npdb = fake\npdb.set_trace()",
            "from pdb import set_trace as stop\nstop = noop\nstop()",
            "from pdb import set_trace as stop\ndef build(stop):\n    stop()",
            "import sys\nsys.breakpointhook = test_hook\nsys.breakpointhook()",
            "import sys\nsys.breakpointhook()\nsys.breakpointhook = test_hook",
            "import pdb\nexec(code)\npdb.set_trace()",
            "import pdb\nstop = pdb.set_trace if enabled else noop\nstop()",
            "import pdb\ndef f():\n    pdb.set_trace()\n    pdb = local",
            "import pdb\n[pdb.set_trace() for pdb in plugins]",
            "import pdb\n(lambda pdb: pdb.set_trace())(fake)",
            "import pdb\nif debug:\n    pdb = other\npdb.set_trace()",
            "pdb.set_trace()\nimport pdb",
            "if enabled:\n    import pdb\npdb.set_trace()",
            "import pdb\nfrom fake import *\npdb.set_trace()",
            "import pdb\npdb.Pdb()\nplugin.set_trace()\n# pdb.set_trace()\n'pdb.set_trace()'",
            "import sys\nsys.settrace(callback)\nsys.set_trace()",
            "from .pdb import set_trace\nset_trace()",
            "def build(breakpoint):\n    stop = breakpoint\n    stop()",
            "import pdb\npdb.set_trace()\nif :",
        ] {
            assert!(calls(&linter, source).is_empty(), "{source}");
        }
    }
}
