//! Closed synthetic API: unique, non-overloaded helpers; plain value types;
//! `Config::Read` returns one setting, `Writer::Set` replaces one output. No
//! implicit conversions, escaping references, macros or side effects of copies.

use std::collections::BTreeMap;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    effects::{apply, Passing, Step, Summary, Trace},
    Inventory, Span,
};
use lintpile_syntax::cpp_receivers::{self as cpp, Body, Duration};

pub type ResultTrace = Trace<usize, usize, Span>;
type Operation<'a> = Step<&'a str, usize, usize>;

// Binding IDs are declaration offsets in this one source. Calls in this
// example are resolved against the closed set, never by a repository search.
fn members<'a>(sites: &[cpp::Site<'_>]) -> Option<Vec<(Operation<'a>, Span)>> {
    let mut body = Vec::new();
    for site in sites {
        let call = site.call;
        let object = call.receiver;
        if !site.guards.is_empty() || object.parameter != object.storage {
            return None;
        }
        let step = match (
            object.type_name,
            call.method,
            call.argument,
            site.initializes,
        ) {
            ("Config", "Read", None, Some((local, duration))) => Step::Read {
                receiver: object.storage.start,
                cache: match duration {
                    Duration::Automatic => None,
                    Duration::Static => Some(local.start),
                    Duration::ThreadLocal => return None,
                },
                into: local.start,
            },
            ("Writer", "Set", Some(value), None) => Step::Assign {
                from: value.start,
                to: object.storage.start,
            },
            _ => return None,
        };
        body.push((step, call.span));
    }
    Some(body)
}

fn summarize<'a>(
    function: &cpp::Definition<'a>,
    definitions: &BTreeMap<&str, cpp::Definition<'a>>,
) -> Option<Summary<&'a str, usize, usize, Span>> {
    let mut parameters = Vec::new();
    for param in &function.parameters {
        if !matches!(param.type_name, "Writer" | "Config") {
            return None;
        }
        let passing = match param.passing {
            cpp::Passing::Value => Passing::Snapshot,
            cpp::Passing::Reference => Passing::Shared,
            cpp::Passing::Pointer => return None,
        };
        parameters.push((param.parameter.start, passing));
    }
    let body = match &function.body {
        Body::Members(sites) => members(sites)?,
        Body::Forward {
            callee,
            arguments,
            span,
        } => {
            let target = definitions.get(callee)?;
            if arguments
                .iter()
                .map(|a| a.type_name)
                .ne(target.parameters.iter().map(|p| p.type_name))
            {
                return None;
            }
            let call = Step::Call {
                function: *callee,
                arguments: arguments.iter().map(|arg| arg.parameter.start).collect(),
                into: None,
            };
            vec![(call, *span)]
        }
    };
    Some(Summary {
        parameters,
        body,
        returns: None,
        inventory: Inventory::Complete,
    })
}

/// Entry contract: caller storage 0 is the writer, 1 is the configuration.
pub fn analyze(source: &str, entries: &[&str]) -> Option<Vec<ResultTrace>> {
    let tree = SupportLang::Cpp.ast_grep(source);
    let root = tree.root();
    // This adapter has no branch selection. Even the condition of an
    // otherwise empty branch could read a dependency.
    if lintpile_syntax::node_has_error(&root) || root.dfs().any(|n| n.kind() == "if_statement") {
        return None;
    }
    let mut definitions = BTreeMap::new();
    for node in root.named_children().filter(|n| !n.is_extra()) {
        if node.field("type")?.text() != "void" {
            return None;
        }
        let def = cpp::definition(&node)?;
        if definitions.insert(def.name, def).is_some() {
            return None;
        }
    }
    let mut summaries = BTreeMap::new();
    for (&name, function) in &definitions {
        summaries.insert(name, summarize(function, &definitions)?);
    }
    entries
        .iter()
        .map(|entry| {
            let signature = definitions.get(entry)?;
            if signature
                .parameters
                .iter()
                .map(|p| p.type_name)
                .ne(["Writer", "Config"])
            {
                return None;
            }
            apply(&summaries, entry, &[0, 1], 256).ok()
        })
        .collect()
}

#[cfg(not(test))]
fn main() {
    let source = "void encode(Config& settings, Writer& sink) {
        static auto quality = settings.Read();
        sink.Set(quality);
    }
    void prime(Writer out, Config& cfg) { encode(cfg, out); }
    void publish(Writer& out, Config& cfg) { encode(cfg, out); }";
    let jobs = ["prime", "publish"];
    let Some(traces) = analyze(source, &jobs) else {
        println!("unsupported");
        return;
    };
    for (job, trace) in jobs.iter().zip(traces) {
        use lintpile_core::effects::Origin;
        match trace.output(&0) {
            Some(Origin::Entry(0)) => println!("{job}: caller writer unchanged"),
            Some(Origin::Event(id)) => {
                let at = trace.events()[*id].site;
                println!(
                    "{job}: caller writer receives {}",
                    &source[at.start..at.end]
                );
            }
            _ => println!("{job}: unexpected output"),
        }
    }
}
