//! Bind a call to an independently established Python function signature.
//! Not a target resolver: require an ordinary free function, no implicit
//! receiver, class name mangling, runtime signature changes or overloads.
use crate::{
    node_has_error,
    python_bindings::name,
    script::{is_operand, ScriptCall},
    SyntaxNode as Py,
};
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use std::collections::BTreeMap;

/// Original expression bytes, not an evaluated value. Defaults are in the
/// declaration source; explicit values are in the call source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Supply {
    Default(Span),
    Explicit(Span),
}

/// One conflict, not necessarily Python's first exception. Missing points
/// to a formal name; all other sites are in the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    Missing(Span),
    ExcessPositional(Span),
    UnexpectedKeyword(Span),
    MultipleValues(Span),
}

struct Parameter {
    name: String,
    site: Span,
    default: Option<Span>,
}

pub struct Signature {
    parameters: Vec<Parameter>,
    positional: usize,
    keywords: BTreeMap<String, usize>,
}

impl Signature {
    /// Build once from a valid `def`. Reject variadics and decorators rather
    /// than assume a closed set of accepted keywords or a transparent wrapper.
    pub fn from_function(function: &Py<'_>) -> Option<Self> {
        if function.lang() != &SupportLang::Python
            || function.kind() != "function_definition"
            || function
                .parent()
                .is_some_and(|p| p.kind() == "decorated_definition")
            || node_has_error(function)
        {
            return None;
        }
        let mut parameters = Vec::new();
        let mut names = BTreeMap::new();
        let mut slash = None;
        let mut star = None;
        let mut optional = false;
        for param in function.field("parameters")?.children().filter(is_operand) {
            let index = parameters.len();
            let (id, default) = match param.kind().as_ref() {
                "positional_separator" if slash.is_none() && star.is_none() && index > 0 => {
                    slash = Some(index);
                    continue;
                }
                "keyword_separator" if star.is_none() => {
                    star = Some(index);
                    continue;
                }
                "identifier" => (param.clone(), None),
                "typed_parameter" => (param.children().find(is_operand)?, None),
                "default_parameter" | "typed_default_parameter" => (
                    param.field("name")?,
                    Some(Span::from(param.field("value")?.range())),
                ),
                _ => return None,
            };
            if id.kind() != "identifier" || (star.is_none() && optional && default.is_none()) {
                return None;
            }
            optional |= default.is_some();
            let key = name(&id).into_owned();
            if names.insert(key.clone(), index).is_some() {
                return None;
            }
            parameters.push(Parameter {
                name: key,
                site: Span::from(id.range()),
                default,
            });
        }
        if star == Some(parameters.len()) {
            return None;
        }
        names.retain(|_, index| *index >= slash.unwrap_or(0));
        Some(Self {
            positional: star.unwrap_or(parameters.len()),
            parameters,
            keywords: names,
        })
    }

    /// `None` means unsupported, never a successful check. Validate the
    /// whole argument list before diagnosing even an early mismatch.
    pub fn bind(&self, call: &ScriptCall<'_>) -> Option<Result<BTreeMap<&str, Supply>, Mismatch>> {
        let args = call.node().field("arguments")?;
        if call.node().lang() != &SupportLang::Python
            || args.kind() != "argument_list"
            || node_has_error(call.node())
        {
            return None;
        }
        let mut values = BTreeMap::new();
        let mut conflict = None;
        let mut keyword = false;
        for (position, arg) in args.children().filter(is_operand).enumerate() {
            let (index, site, value) = match arg.kind().as_ref() {
                "list_splat" | "dictionary_splat" => return None,
                "keyword_argument" => {
                    keyword = true;
                    let id = arg.field("name")?;
                    let site = Span::from(id.range());
                    let Some(&index) = self.keywords.get(name(&id).as_ref()) else {
                        conflict.get_or_insert(Mismatch::UnexpectedKeyword(site));
                        continue;
                    };
                    (index, site, Span::from(arg.field("value")?.range()))
                }
                _ if keyword => return None,
                _ if position >= self.positional => {
                    conflict.get_or_insert(Mismatch::ExcessPositional(Span::from(arg.range())));
                    continue;
                }
                _ => {
                    let site = Span::from(arg.range());
                    (position, site, site)
                }
            };
            let key = self.parameters[index].name.as_str();
            if values.insert(key, Supply::Explicit(value)).is_some() {
                conflict.get_or_insert(Mismatch::MultipleValues(site));
            }
        }
        if let Some(error) = conflict {
            return Some(Err(error));
        }
        for param in &self.parameters {
            if let std::collections::btree_map::Entry::Vacant(slot) = values.entry(&param.name) {
                let Some(value) = param.default else {
                    return Some(Err(Mismatch::Missing(param.site)));
                };
                slot.insert(Supply::Default(value));
            }
        }
        Some(Ok(values))
    }
}
