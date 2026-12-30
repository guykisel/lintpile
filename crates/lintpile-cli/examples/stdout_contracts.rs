//! Opt-in static Python and Rust producer audit. No project imports or execution.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    protocol::{Rule as Protocol, Step},
    Confidence, FileContext, Inventory, LintpileConfig, Rule, RuleCategory, RuleContext,
    RuleMetadata, Severity, Span, WorkspaceAnalysis,
};
use lintpile_syntax::{
    output::{Line, Stream, Trace, Write},
    python_output, rust_output,
    selected_path::Stop,
};
use std::collections::BTreeMap;
#[cfg(not(test))]
use std::process::ExitCode;

#[derive(Clone, Copy)]
pub enum Contract {
    Json,
    McpStdio,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Routing {
    Separate,
    Merged,
}

struct Input<'a> {
    file: &'a FileContext,
    path: Trace,
    routing: Routing,
    complete: bool,
}

#[derive(Clone, Copy)]
enum Record {
    Blank,
    Text,
    Fragment,
    Json,
    Message,
    Serialized,
}

impl Input<'_> {
    fn records(&self) -> impl Iterator<Item = (Record, Span)> + '_ {
        self.path.writes.iter().filter_map(|write| {
            if self.routing == Routing::Separate && write.stream == Stream::Stderr {
                return None;
            }
            let record = match write.line {
                Line::Pretty | Line::Serialized => Record::Serialized,
                Line::Literal(content) => {
                    let text = self.file.snippet(content)?;
                    if text.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
                        Record::Blank
                    } else {
                        match serde_json::from_str::<serde_json::Value>(text) {
                            Ok(value) if value["jsonrpc"] == "2.0" => Record::Message,
                            Ok(_) => Record::Json,
                            Err(error) if error.is_eof() => Record::Fragment,
                            Err(_) => Record::Text,
                        }
                    }
                }
            };
            Some((record, write.site))
        })
    }
}

fn single(input: &Input<'_>, out: &mut RuleContext<'_>) {
    let protocol = Protocol {
        transition: |seen, record| match record {
            Record::Blank | Record::Fragment => Step::Stay,
            Record::Text => Step::Reject("Unexpected text on single-document JSON output"),
            _ if seen.is_some() => Step::Reject("Second JSON value on single-document output"),
            Record::Json | Record::Message | Record::Serialized => Step::Enter(()),
        },
        unfinished: |()| None,
    };
    let mut trace = protocol.start();
    let mut emitted = false;
    for (record, site) in input.records() {
        if let Some(hit) = trace.observe((), record, site) {
            let mut finding = out.report(input.file.location(hit.at), hit.reason);
            if let Some(previous) = hit.previous {
                finding.related(input.file.location(previous), "First JSON value");
            } else if let Some((_, next)) = input
                .records()
                .find(|(r, _)| !matches!(r, Record::Blank | Record::Text))
            {
                finding.related(input.file.location(next), "JSON value on the same stream");
            }
            return;
        }
        if !matches!(record, Record::Blank) {
            emitted = true;
        }
    }
    if !emitted && input.complete {
        out.report(
            input.file.location(input.path.entry),
            "No JSON document on this output path",
        );
    }
}

fn mcp(input: &Input<'_>, out: &mut RuleContext<'_>) {
    for (record, site) in input.records() {
        let why = match record {
            Record::Serialized | Record::Message => continue,
            Record::Blank => "Blank line on MCP stdio",
            Record::Text | Record::Fragment => "Non-JSON line on MCP stdio",
            Record::Json => "JSON line without the JSON-RPC 2.0 marker on MCP stdio",
        };
        out.report(input.file.location(site), why);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    EntryUnavailable,
    Statement(Span),
    FailedSetup(Span),
    Fragment(Span),
    Multiline(Span),
}

impl Gap {
    pub fn site(self) -> Option<Span> {
        match self {
            Self::EntryUnavailable => None,
            Self::Statement(s) | Self::FailedSetup(s) | Self::Fragment(s) | Self::Multiline(s) => {
                Some(s)
            }
        }
    }

    #[cfg(not(test))]
    fn reason(self) -> &'static str {
        match self {
            Self::EntryUnavailable => "entry_unavailable",
            Self::Statement(_) => "unsupported_statement",
            Self::FailedSetup(_) => "setup_failed",
            Self::Fragment(_) => "fragment",
            Self::Multiline(_) => "multiline_possible",
        }
    }
}

#[derive(Debug, Default)]
pub struct Evidence {
    pub reached: Vec<Span>,
    pub setup: Option<Span>,
    pub sites: Vec<Write>,
    pub gap: Option<Gap>,
}

pub fn audit(
    file: &FileContext,
    entry: &str,
    flags: &BTreeMap<String, bool>,
    contract: Contract,
    routing: Routing,
) -> (WorkspaceAnalysis, Evidence) {
    let (id, name) = match contract {
        Contract::Json => ("io/single-json", "Single JSON document"),
        Contract::McpStdio => ("io/mcp-stdio", "MCP stdio lines"),
    };
    let mut meta = RuleMetadata::new("stdout", id, name, name, Severity::Warning);
    meta.confidence = Confidence::Medium;
    meta.category = RuleCategory::Correctness;
    let rule = match contract {
        Contract::Json => Rule::new(meta, single),
        Contract::McpStdio => Rule::new(meta, mcp),
    };
    let mut result = WorkspaceAnalysis::default();
    let mut evidence = Evidence::default();
    let input = file.text().and_then(|text| {
        let (path, sites) = if file.rel_path.extension() == Some("rs") {
            rust_output::inspect(&SupportLang::Rust.ast_grep(text).root(), entry, flags)?
        } else {
            python_output::inspect(&SupportLang::Python.ast_grep(text).root(), entry, flags)?
        };
        evidence.sites = sites;
        evidence.setup = path.call;
        evidence.reached = path.writes.iter().map(|w| w.site).collect();
        let mut input = Input {
            file,
            path,
            routing,
            complete: false,
        };
        let gap = match contract {
            Contract::Json => input
                .records()
                .find(|(r, _)| matches!(r, Record::Fragment))
                .map(|(_, site)| Gap::Fragment(site)),
            Contract::McpStdio => input
                .path
                .writes
                .iter()
                .find(|w| {
                    w.line == Line::Pretty
                        && (routing == Routing::Merged || w.stream == Stream::Stdout)
                })
                .map(|w| Gap::Multiline(w.site)),
        };
        // A helper may be defined before or after the caller. Only execution
        // order, never increasing source offsets, identifies the prefix.
        if let Some(site) = gap.and_then(Gap::site)
            && let Some(index) = input.path.writes.iter().position(|w| w.site == site)
        {
            input.path.writes.truncate(index);
        }
        evidence.gap = gap.or_else(|| {
            input.path.stop.map(|stop| match stop {
                Stop::Unknown(site) => Gap::Statement(site),
                Stop::Failed(site) => Gap::FailedSetup(site),
            })
        });
        input.complete = evidence.gap.is_none();
        Some(input)
    });
    if input.is_none() {
        evidence.gap = Some(Gap::EntryUnavailable);
    }
    if evidence.gap.is_some() {
        result.inventory = Inventory::Partial;
    }
    rule.evaluate(&LintpileConfig::default(), || input, &mut result);
    (result, evidence)
}

#[cfg(not(test))]
fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    use std::io::{Read, Write};
    let mut args = std::env::args().skip(1);
    let usage =
        "expected json|mcp-stdio FILE.py|FILE.rs FUNCTION [--merge-stderr] [FLAG=true|false ...]";
    let receiver = args.next().ok_or(usage)?;
    let contract = match receiver.as_str() {
        "json" => Contract::Json,
        "mcp-stdio" => Contract::McpStdio,
        _ => return Err(usage.into()),
    };
    let path = args.next().ok_or(usage)?;
    let entry = args.next().ok_or(usage)?;
    let mut routing = Routing::Separate;
    let mut flags = BTreeMap::new();
    for arg in args {
        if arg == "--merge-stderr" {
            routing = Routing::Merged;
        } else {
            let (key, value) = arg.split_once('=').ok_or(usage)?;
            if flags.insert(key.to_owned(), value.parse()?).is_some() {
                return Err(usage.into());
            }
        }
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?
        .take(1_048_577)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 1_048_576 {
        return Err("source exceeds 1 MiB".into());
    }
    let file = FileContext::from_bytes(path.clone().into(), path.into(), bytes);
    let (result, evidence) = audit(&file, &entry, &flags, contract, routing);
    let complete = result.inventory == Inventory::Complete;
    let report = serde_json::json!({
        "receiver": receiver, "file": file.rel_path, "function": entry, "flags": flags,
        "merged_stderr": routing == Routing::Merged, "trace_complete": complete,
        "stopped_at": evidence.gap.and_then(Gap::site).map(|s| file.location(s)), "reason": evidence.gap.map(Gap::reason),
        "setup_call": evidence.setup.map(|s|file.location(s)),
        "reached": evidence.reached, "recognized_sites": evidence.sites.iter().map(|w|w.site).collect::<Vec<_>>(),
        "diagnostics": result.diagnostics,
    });
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{report}")?;
    stdout.flush()?;
    Ok(ExitCode::from(if complete {
        u8::from(!result.diagnostics.is_empty())
    } else {
        2
    }))
}

#[cfg(not(test))]
fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        eprintln!("{err}");
        ExitCode::from(2)
    })
}
