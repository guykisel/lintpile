//! Evidence from one direct Rust process builder, without running the child.
//! The caller must establish that the spelling denotes `std::process::Command`,
//! and which code is active. No binding, shell, macro or control-flow analysis.
use crate::SyntaxNode;
use ast_grep_language::SupportLang;

/// One variable immediately before launch, relative to the parent at launch.
/// No host lookup. Even an inherited key might not exist in the parent.
#[derive(Clone)]
pub enum Environment<'tree> {
    Inherited,
    /// The clearing or removing method name.
    Absent(SyntaxNode<'tree>),
    /// The supplied expression, not necessarily a literal.
    Set(SyntaxNode<'tree>),
}

enum Change<'tree> {
    Clear(SyntaxNode<'tree>),
    Key(String, Environment<'tree>),
}

/// All nodes retain original byte ranges. Arguments exclude the executable.
pub struct CommandSite<'tree> {
    pub call: SyntaxNode<'tree>,
    pub program: SyntaxNode<'tree>,
    pub arguments: Vec<SyntaxNode<'tree>>,
    /// Last explicit directory expression, or the launch-time default.
    pub directory: Option<SyntaxNode<'tree>>,
    changes: Vec<Change<'tree>>,
}

/// Plain double-quoted text only. Never substitute a literal nested inside
/// another expression, interpret escapes or guess a runtime value.
pub fn plain(node: &SyntaxNode<'_>) -> Option<String> {
    if node.kind() != "string_literal" {
        return None;
    }
    let text = node.text();
    let value = text.strip_prefix('"')?.strip_suffix('"')?;
    (!value.contains(['\\', '\r', '\0'])).then(|| value.to_owned())
}

fn operands<'tree>(node: &SyntaxNode<'tree>) -> Vec<SyntaxNode<'tree>> {
    node.children()
        .filter(|n| n.is_named() && !n.is_extra())
        .collect()
}

impl<'tree> CommandSite<'tree> {
    /// Pass a status, output or spawn call, not a surrounding unwrap.
    /// Refuse unknown builder steps, computed keys and variable-length
    /// argument lists instead of silently assuming defaults or shifting slots.
    pub fn from_node(call: &SyntaxNode<'tree>) -> Option<Self> {
        if call.lang() != &SupportLang::Rust || call.kind() != "call_expression" {
            return None;
        }
        let launch = call.field("function")?;
        if launch.kind() != "field_expression"
            || !matches!(
                launch.field("field")?.text().as_ref(),
                "status" | "output" | "spawn"
            )
            || !operands(&call.field("arguments")?).is_empty()
            || crate::node_has_error(call)
            || call.dfs().any(|n| n.kind() == "attribute_item")
        {
            return None;
        }
        let mut receiver = launch.field("value")?;
        let mut arguments = Vec::new();
        let mut directory = None;
        let mut changes = Vec::new();
        // Walk backwards, so the first matching environment change wins.
        loop {
            if receiver.kind() != "call_expression" {
                return None;
            }
            let function = receiver.field("function")?;
            let args = operands(&receiver.field("arguments")?);
            if function.kind() == "scoped_identifier"
                && matches!(
                    function.text().as_ref(),
                    "Command::new" | "std::process::Command::new"
                )
            {
                let [program] = args.as_slice() else {
                    return None;
                };
                arguments.reverse();
                return Some(Self {
                    call: call.clone(),
                    program: program.clone(),
                    arguments,
                    directory,
                    changes,
                });
            }
            if function.kind() != "field_expression" {
                return None;
            }
            let method = function.field("field")?;
            match (method.text().as_ref(), args.as_slice()) {
                ("arg", [value]) => arguments.push(value.clone()),
                ("args", [array])
                    if array.kind() == "array_expression" && array.field("length").is_none() =>
                {
                    arguments.extend(operands(array).into_iter().rev());
                }
                ("current_dir", [value]) => {
                    directory.get_or_insert_with(|| value.clone());
                }
                ("env_clear", []) => changes.push(Change::Clear(method.clone())),
                ("env_remove", [key]) => changes.push(Change::Key(
                    plain(key)?,
                    Environment::Absent(method.clone()),
                )),
                ("env", [key, value]) => {
                    changes.push(Change::Key(plain(key)?, Environment::Set(value.clone())));
                }
                _ => return None,
            }
            receiver = function.field("value")?;
        }
    }

    /// Supply the target's key comparison (for example ASCII-insensitive
    /// for a Windows project restricted to ASCII variable names).
    pub fn environment(&self, matches: impl Fn(&str) -> bool) -> Environment<'tree> {
        for change in &self.changes {
            match change {
                Change::Clear(site) => return Environment::Absent(site.clone()),
                Change::Key(key, value) if matches(key) => {
                    return value.clone();
                }
                Change::Key(..) => {}
            }
        }
        Environment::Inherited
    }
}
