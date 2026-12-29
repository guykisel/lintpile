//! Two project rules over a deliberately closed Python input: one plain
//! forwarding function, simple module assignments, then one positional call.
//! Assume the two external APIs are supplied by the host. Never run the code.
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    values::{Forwarding, Values},
    FileContext, LintpileConfig, Rule, RuleContext, RuleMetadata, Severity, Span,
    WorkspaceAnalysis,
};

type Py<'a> = Node<'a, StrDoc<SupportLang>>;

#[derive(PartialEq, Eq)]
enum Api {
    Press,
    Flag,
}

struct Evidence {
    api: Api,
    token: Span,
    argument: Span,
    parameter: Span,
    forwarded: Span,
}

fn span(node: &Py<'_>) -> Span {
    let r = node.range();
    Span::new(r.start, r.end)
}

fn name(node: &Py<'_>) -> Option<String> {
    (node.kind() == "identifier" && node.text().is_ascii()).then(|| node.text().into_owned())
}

fn single<'a>(parent: &Py<'a>) -> Option<Py<'a>> {
    let mut nodes = parent.named_children().filter(|n| !n.is_extra());
    let first = nodes.next()?;
    nodes.next().is_none().then_some(first)
}

fn value(node: &Py<'_>, locals: &Values<String, Span>) -> Option<Span> {
    if node.kind() == "string" {
        let text = node.text();
        // This project uses single-quoted, plain ASCII IDs only.
        let key = text.strip_prefix('\'')?.strip_suffix('\'')?;
        return (!key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .then(|| span(node));
    }
    locals.get(&name(node)?).copied()
}

struct Helper {
    name: String,
    target: String,
    api: Api,
    projection: Forwarding<Span>,
}

fn summarize(def: &Py<'_>) -> Option<Helper> {
    if def.kind() != "function_definition"
        || def.child(0)?.kind() != "def"
        || def.field("return_type").is_some()
        || def.field("type_parameters").is_some()
    {
        return None;
    }
    let helper = name(&def.field("name")?)?;
    let params = def.field("parameters")?;
    let formals = params
        .named_children()
        .filter(|p| !p.is_extra())
        .map(|p| Some((name(&p)?, span(&p))))
        .collect::<Option<Vec<_>>>()?;
    let frame = Values::parameters(formals)?;
    let ret = single(&def.field("body")?)?;
    if ret.kind() != "return_statement" || ret.children().any(|n| n.kind() == ",") {
        return None;
    }
    let call = single(&ret)?;
    if call.kind() != "call" {
        return None;
    }
    let target = name(&call.field("function")?)?;
    if helper == target || frame.get(&target).is_some() {
        return None;
    }
    let api = match target.as_str() {
        "press" => Api::Press,
        "has_flag" => Api::Flag,
        _ => return None,
    };
    let forwarded = single(&call.field("arguments")?)?;
    let projection = frame.forwarding(&name(&forwarded)?, span(&forwarded))?;

    Some(Helper {
        name: helper,
        target,
        api,
        projection,
    })
}

fn trace(ctx: &FileContext) -> Option<Evidence> {
    let tree = SupportLang::Python.ast_grep(ctx.text()?);
    let root = tree.root();
    if root.dfs().any(|n| n.is_error() || n.is_missing()) {
        return None;
    }
    let statements: Vec<_> = root.named_children().filter(|n| !n.is_extra()).collect();
    let [def, writes @ .., invocation] = statements.as_slice() else {
        return None;
    };
    let Helper {
        name: helper,
        target,
        api,
        projection,
    } = summarize(def)?;
    let mut locals = Values::new();
    for stmt in writes {
        if stmt.kind() != "expression_statement" {
            return None;
        }
        let assignment = single(stmt)?;
        if assignment.kind() != "assignment" || assignment.field("type").is_some() {
            return None;
        }
        let key = name(&assignment.field("left")?)?;
        if key == helper || key == target {
            return None;
        }
        let rhs = assignment.field("right")?;
        if let Some(source) = name(&rhs) {
            locals.get(&source)?;
            locals.copy_from(key, &source);
        } else {
            locals.set(key, value(&rhs, &locals)?);
        }
    }
    if invocation.kind() != "expression_statement" {
        return None;
    }
    let invoke = single(invocation)?;
    if invoke.kind() != "call" || name(&invoke.field("function")?)? != helper {
        return None;
    }
    let args = invoke.field("arguments")?;
    if args.kind() != "argument_list" {
        return None;
    }
    let actuals = args
        .named_children()
        .filter(|n| !n.is_extra())
        .map(|n| Some((span(&n), value(&n, &locals)?)))
        .collect::<Option<Vec<_>>>()?;
    let &(argument, token) = projection.select(&actuals)?;
    Some(Evidence {
        api,
        token,
        argument,
        parameter: *projection.declaration(),
        forwarded: *projection.use_site(),
    })
}

fn report(ctx: &FileContext, fact: &Evidence, at: Span, message: &str, out: &mut RuleContext<'_>) {
    let mut hit = out.report(ctx.location(at), message);
    if fact.argument != fact.token {
        hit.related(ctx.location(fact.argument), "actual argument");
    }
    hit.related(ctx.location(fact.parameter), "parameter")
        .related(ctx.location(fact.forwarded), "forwarded here");
}

pub fn check(ctx: &FileContext) -> WorkspaceAnalysis {
    let rules = [
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/action",
                "Action",
                "Check action catalog",
                Severity::Error,
            ),
            |(ctx, fact): &(&FileContext, Evidence), out| {
                if fact.api == Api::Press && ctx.snippet(fact.token) != Some("'jump'") {
                    report(ctx, fact, fact.token, "Unknown action", out);
                }
            },
        ),
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/flag",
                "Flag",
                "Check known flag writers",
                Severity::Warning,
            ),
            |(ctx, fact): &(&FileContext, Evidence), out| {
                let content = Span::new(fact.token.start + 1, fact.token.end - 1);
                if fact.api == Api::Flag && ctx.snippet(content) != Some("harbor") {
                    report(ctx, fact, content, "No writer for flag", out);
                }
            },
        ),
    ];
    let mut out = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &rules,
        &LintpileConfig::default(),
        || Some((ctx, trace(ctx)?)),
        &mut out,
    );
    out
}

#[cfg(not(test))]
fn main() {
    let source =
        b"def route(a,b): return press(b)\nkey='jupm'\nsaved=key\nkey='jump'\nroute(key,saved)";
    let ctx = FileContext::from_bytes("player.py".into(), "player.py".into(), source.to_vec());
    for hit in check(&ctx).diagnostics {
        let token = hit
            .location
            .span
            .and_then(|s| ctx.snippet(s))
            .unwrap_or("?");
        println!("{}: {} {token}", hit.rule_id, hit.message);
    }
}
