//! Repository-only structural contracts. Check that every syntactic path to
//! each direct write crosses its refusal guard or checked conversion.
//! Not a proof about arbitrary helpers, file identity, races or macro expansion.
#[cfg(not(test))]
use std::{env, fs, process::ExitCode};

#[cfg(not(test))]
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::graph::flow::{Effect, Fact, Outcome};
use lintpile_syntax::{
    rust_flow::{before, Action, Site},
    SyntaxNode,
};

#[derive(Clone, Copy, Debug)]
pub enum Contract {
    Starter,
    Baseline,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Op {
    Pass,
    Checked,
    NewTarget,
}

impl Contract {
    fn operation(self, site: Site<'_>, block: &SyntaxNode<'_>) -> Option<Action<Op>> {
        match site {
            Site::Branch(condition, taken) => {
                if matches!(self, Self::Starter) && condition.matches("target.exists() && !force") {
                    return Some(Action::Next(if taken { Op::Pass } else { Op::Checked }));
                }
                // An additional conditional around a refusal need not run.
                (condition.kind() == "identifier").then_some(Action::Next(Op::Pass))
            }
            Site::Statement(node) => {
                if node.kind() == "macro_invocation" && node.field("macro")?.text() == "bail" {
                    return Some(Action::Stop);
                }
                let known = match self {
                    Self::Starter
                        if node.matches("let target = cwd.join(LintpileConfig::FILE_NAME);") =>
                    {
                        return Some(Action::Next(Op::NewTarget));
                    }
                    Self::Starter => node.matches(
                        "let starter = toml::to_string_pretty(&LintpileConfig::default())?;",
                    ),
                    Self::Baseline => {
                        // A checked binding inside a branch cannot establish the
                        // identity of the outer variable used at the write.
                        if node.parent()?.range() == block.range()
                            && node.matches("let base = baseline::Snapshot::try_from(&result)?;")
                        {
                            return Some(Action::Next(Op::Checked));
                        }
                        false
                    }
                };
                known.then_some(Action::Next(Op::Pass))
            }
        }
    }

    pub fn check(self, root: &SyntaxNode<'_>, path: &str) -> Result<(), String> {
        let (name, candidate, required) = match self {
            Self::Starter => ("cmd_init", "fs::write($$$)", "fs::write(&target, starter)"),
            Self::Baseline => ("run_check", "$BASE.save($$$)", "base.save(&write_path)"),
        };
        let mut functions = root.named_children().filter(|n| {
            n.kind() == "function_item" && n.field("name").is_some_and(|id| id.text() == name)
        });
        let function = functions.next().ok_or("missing function")?;
        let mut calls = function.find_all(candidate);
        let call = calls.next().ok_or("missing write")?;
        if functions.next().is_some() || calls.next().is_some() || !call.matches(required) {
            return Err("changed write inventory".into());
        }
        let statement = call
            .parent()
            .filter(|n| n.kind() == "try_expression")
            .and_then(|n| n.parent())
            .filter(|n| n.kind() == "expression_statement")
            .ok_or("unsupported write shape")?;
        let block = statement.parent().ok_or("missing block")?;
        let body = function.field("body").ok_or("missing body")?;
        let expected = match self {
            Self::Starter => body,
            Self::Baseline => block
                .parent()
                .filter(|n| {
                    n.kind() == "if_expression"
                        && n.matches("if let Some(write_path) = args.write_baseline { $$$ }")
                })
                .filter(|n| {
                    n.parent()
                        .and_then(|stmt| stmt.parent())
                        .is_some_and(|outer| outer.range() == body.range())
                })
                .and_then(|n| n.field("consequence"))
                .ok_or("missing baseline block")?,
        };
        if expected.range() != block.range() {
            return Err("unexpected write scope".into());
        }
        let prefix = before(&statement, path, |site| self.operation(site, &block))
            .ok_or("unsupported statement before write")?;
        let flow = prefix
            .graph
            .flow_from(&prefix.entry, &(), Fact::Absent, |edge| match edge.kind {
                Op::Pass => Effect::Preserve,
                Op::NewTarget => Effect::Set(Fact::Absent),
                Op::Checked => Effect::Set(Fact::Holds),
            });
        match flow.at(&prefix.before) {
            Outcome::Guaranteed => Ok(()),
            Outcome::Bypass(steps) => Err(format!(
                "unguarded write at bytes {:?}; path via {:?}",
                call.range(),
                steps.iter().filter_map(|s| s.site.span).collect::<Vec<_>>()
            )),
            Outcome::Unknown | Outcome::Unreachable => Err("no verified arrival at write".into()),
        }
    }
}

#[cfg(not(test))]
fn main() -> Result<ExitCode, std::io::Error> {
    let path = env::args()
        .nth(1)
        .unwrap_or_else(|| "crates/lintpile-app/src/lib.rs".to_string());
    let tree = SupportLang::Rust.ast_grep(&fs::read_to_string(&path)?);
    let root = tree.root();
    if lintpile_syntax::node_has_error(&root) {
        eprintln!("{path}: unsupported Rust syntax");
        return Ok(ExitCode::FAILURE);
    }
    let mut status = ExitCode::SUCCESS;
    for contract in [Contract::Starter, Contract::Baseline] {
        if let Err(problem) = contract.check(&root, &path) {
            eprintln!("{path}: {contract:?}: {problem}");
            status = ExitCode::FAILURE;
        }
    }
    Ok(status)
}
