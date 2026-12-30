//! Bind a globally qualified C++ free call or a direct [member call](members)
//! within one closed target. Establish visibility before ranking overloads.
//! This is not evidence of reachability, dispatch through an object or a build.

use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use std::collections::BTreeMap;
use std::ptr;

pub mod members;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scalar {
    Bool,
    Int,
    Float,
    Double,
}

/// Better conversions sort first. Only compare ranks for the same argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Exact,
    Promotion,
    Conversion,
}

impl Scalar {
    fn rank(self, to: Self) -> Rank {
        if self == to {
            Rank::Exact
        } else if matches!(
            (self, to),
            (Self::Bool, Self::Int) | (Self::Float, Self::Double)
        ) {
            Rank::Promotion
        } else {
            Rank::Conversion
        }
    }
}

/// A small literal subset for use as the argument classifier. Assume 32-bit
/// int. No octal, exponent, sign, user-defined suffix or expression inference.
pub fn literal(arg: &SyntaxNode<'_>) -> Option<Scalar> {
    match arg.kind().as_ref() {
        "true" | "false" => Some(Scalar::Bool),
        "number_literal" => {
            let text = arg.text();
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            if let Some((whole, fraction)) = text.split_once('.') {
                let tail = fraction.trim_end_matches(['f', 'F']);
                if !digits(whole) || !digits(tail) {
                    return None;
                }
                match fraction.len() - tail.len() {
                    0 => Some(Scalar::Double),
                    1 => Some(Scalar::Float),
                    _ => None,
                }
            } else {
                (digits(&text)
                    && (text == "0" || !text.starts_with('0'))
                    && text.parse::<i32>().is_ok())
                .then_some(Scalar::Int)
            }
        }
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Gap {
    IncompleteTarget,
    Unsupported,
    NoViableDeclaration,
    AmbiguousCall,
    MissingDefinition,
    MultipleDefinitions,
}

pub struct Argument<'t> {
    pub expression: SyntaxNode<'t>,
    pub from: Scalar,
    pub to: Scalar,
    pub rank: Rank,
}

#[derive(Clone)]
pub struct Site<'t> {
    pub unit: &'t str,
    pub node: SyntaxNode<'t>,
}

pub struct Binding<'t> {
    pub call: Site<'t>,
    /// First visible declaration in `call.unit`, possibly the definition itself.
    pub declaration: SyntaxNode<'t>,
    pub arguments: Vec<Argument<'t>>,
    pub definition: Site<'t>,
}

type Name<'t> = Vec<&'t str>;
type Overloads<'t, T> = BTreeMap<Name<'t>, BTreeMap<Vec<Scalar>, T>>;

struct Function<'t> {
    result: &'t str,
    bodies: Vec<Site<'t>>,
}

struct Unit<'t> {
    root: SyntaxNode<'t>,
    declarations: Overloads<'t, SyntaxNode<'t>>,
}

pub struct Target<'t> {
    units: BTreeMap<&'t str, Unit<'t>>,
    functions: Overloads<'t, Function<'t>>,
}

impl<'t> Target<'t> {
    /// Supply all active translation units (unique IDs) for one snapshot,
    /// including `None` for unread inputs. Already account for headers and
    /// macros. Require ordinary external linkage and valid C++ declarations.
    /// Only ordinary named namespaces (32 levels), ASCII identifiers and
    /// simple by-value scalar signatures (or a void result) are supported.
    /// A rejected unit blocks lookup rather than dropping overloads.
    pub fn new(roots: BTreeMap<&'t str, Option<SyntaxNode<'t>>>) -> Result<Self, Gap> {
        let mut functions = BTreeMap::new();
        let mut units = BTreeMap::new();
        for (id, input) in roots {
            let root = checked_root(input)?;
            let mut declarations = BTreeMap::new();
            collect(id, &root, &[], &mut declarations, &mut functions).ok_or(Gap::Unsupported)?;
            units.insert(id, Unit { root, declarations });
        }
        Ok(Self { units, functions })
    }

    /// Require a globally qualified call node in the indexed caller and an
    /// established scalar type for each argument. Return `None` for
    /// unknown types, packs, braced lists or user-defined conversions.
    pub fn resolve(
        &self,
        caller: &str,
        call: &SyntaxNode<'t>,
        classify: impl FnMut(&SyntaxNode<'t>) -> Option<Scalar>,
    ) -> Result<Binding<'t>, Gap> {
        let (&unit, source) = self
            .units
            .get_key_value(caller)
            .ok_or(Gap::IncompleteTarget)?;
        if !ptr::eq(source.root.get_doc(), call.get_doc()) || call.kind() != "call_expression" {
            return Err(Gap::Unsupported);
        }
        let function_name = call.field("function").ok_or(Gap::Unsupported)?;
        if function_name.kind() != "qualified_identifier" || function_name.field("scope").is_some()
        {
            return Err(Gap::Unsupported);
        }
        let key = qualified(function_name).ok_or(Gap::Unsupported)?;
        let args = arguments(call, classify)?;
        let visible = source
            .declarations
            .get(&key)
            .ok_or(Gap::NoViableDeclaration)?;
        let candidates = visible
            .iter()
            .filter(|(_, node)| node.range().start < call.range().start)
            .map(|(params, node)| Candidate {
                params,
                adds_const: false,
                value: (params, node),
            });
        let ((params, declaration), arguments) = select(args, candidates)?;
        let body = match self.functions[&key][params].bodies.as_slice() {
            [] => return Err(Gap::MissingDefinition),
            [only] => only,
            _ => return Err(Gap::MultipleDefinitions),
        };
        Ok(Binding {
            call: Site {
                unit,
                node: call.clone(),
            },
            declaration: declaration.clone(),
            arguments,
            definition: body.clone(),
        })
    }
}

fn checked_root(input: Option<SyntaxNode<'_>>) -> Result<SyntaxNode<'_>, Gap> {
    let root = input.ok_or(Gap::IncompleteTarget)?;
    if root.lang() != &SupportLang::Cpp
        || root.parent().is_some()
        || root.kind() != "translation_unit"
        || root.get_inner_node().has_error()
        || root.dfs().any(|n| n.kind().starts_with("preproc_"))
    {
        return Err(Gap::Unsupported);
    }
    Ok(root)
}

struct Candidate<'a, T> {
    params: &'a [Scalar],
    adds_const: bool,
    value: T,
}

fn arguments<'t>(
    call: &SyntaxNode<'t>,
    mut classify: impl FnMut(&SyntaxNode<'t>) -> Option<Scalar>,
) -> Result<Vec<(SyntaxNode<'t>, Scalar)>, Gap> {
    let list = call.field("arguments").ok_or(Gap::Unsupported)?;
    list.named_children()
        .filter(|n| !n.is_extra())
        .map(|node| classify(&node).map(|ty| (node, ty)).ok_or(Gap::Unsupported))
        .collect()
}

// Every scalar conversion here is viable. Better means no worse on any
// argument (including the implicit object) and strictly better on at least one.
fn select<'t, 'a, T>(
    args: Vec<(SyntaxNode<'t>, Scalar)>,
    candidates: impl Iterator<Item = Candidate<'a, T>> + Clone,
) -> Result<(T, Vec<Argument<'t>>), Gap> {
    let better = |a: &Candidate<'_, T>, b: &Candidate<'_, T>| {
        if a.adds_const && !b.adds_const {
            return false;
        }
        let mut wins = a.adds_const != b.adds_const;
        for ((_, ty), (x, y)) in args.iter().zip(a.params.iter().zip(b.params)) {
            match ty.rank(*x).cmp(&ty.rank(*y)) {
                std::cmp::Ordering::Less => wins = true,
                std::cmp::Ordering::Greater => return false,
                std::cmp::Ordering::Equal => {}
            }
        }
        wins
    };
    let mut viable = candidates
        .filter(|c| c.params.len() == args.len())
        .enumerate();
    let (index, best) = viable
        .clone()
        .reduce(|best, next| if better(&next.1, &best.1) { next } else { best })
        .ok_or(Gap::NoViableDeclaration)?;
    if viable.any(|(i, other)| i != index && !better(&best, &other)) {
        return Err(Gap::AmbiguousCall);
    }
    let params = best.params;
    Ok((
        best.value,
        args.into_iter()
            .zip(params)
            .map(|((expression, from), &to)| Argument {
                expression,
                from,
                to,
                rank: from.rank(to),
            })
            .collect(),
    ))
}

fn text<'t>(node: &SyntaxNode<'t>) -> &'t str {
    &node.get_doc().src[node.range()]
}

fn identifier<'t>(node: &SyntaxNode<'t>) -> Option<&'t str> {
    let id = text(node);
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        .then_some(id)
}

fn qualified(mut node: SyntaxNode<'_>) -> Option<Name<'_>> {
    let mut parts = Vec::new();
    while node.kind() == "qualified_identifier" {
        if let Some(scope) = node.field("scope") {
            if scope.kind() != "namespace_identifier" {
                return None;
            }
            parts.push(identifier(&scope)?);
        }
        node = node.field("name")?;
    }
    if node.kind() != "identifier" {
        return None;
    }
    parts.push(identifier(&node)?);
    Some(parts)
}

fn parameters(list: &SyntaxNode<'_>) -> Option<Vec<Scalar>> {
    let mut types = Vec::new();
    for p in list.children().filter(|n| !n.is_extra()) {
        match p.kind().as_ref() {
            "(" | ")" | "," => continue,
            "parameter_declaration" => {}
            _ => return None,
        }
        let ty = p.field("type")?;
        if p.named_children()
            .filter(|n| !n.is_extra())
            .any(|n| n.range() != ty.range() && n.kind() != "identifier")
        {
            return None;
        }
        types.push(match text(&ty) {
            "bool" => Scalar::Bool,
            "int" => Scalar::Int,
            "double" => Scalar::Double,
            "float" => Scalar::Float,
            _ => return None,
        });
    }
    Some(types)
}

fn namespace<'t>(parent: &[&'t str], node: &SyntaxNode<'t>) -> Option<Name<'t>> {
    let mut path = parent.to_vec();
    let name = node.field("name")?;
    if node.children().any(|n| n.kind() == "inline") {
        return None;
    }
    match name.kind().as_ref() {
        "namespace_identifier" => path.push(identifier(&name)?),
        "nested_namespace_specifier" => {
            for part in name.children().filter(|n| !n.is_extra()) {
                match part.kind().as_ref() {
                    "namespace_identifier" => path.push(identifier(&part)?),
                    "::" => {}
                    _ => return None,
                }
            }
        }
        _ => return None,
    }
    (path.len() <= 32).then_some(path)
}

fn collect<'t>(
    unit: &'t str,
    block: &SyntaxNode<'t>,
    path: &[&'t str],
    declarations: &mut Overloads<'t, SyntaxNode<'t>>,
    functions: &mut Overloads<'t, Function<'t>>,
) -> Option<()> {
    for node in block.named_children().filter(|n| !n.is_extra()) {
        if node.kind() == "namespace_definition" {
            let nested = namespace(path, &node)?;
            collect(unit, &node.field("body")?, &nested, declarations, functions)?;
            continue;
        }
        let definition = match node.kind().as_ref() {
            "function_definition" if node.field("body")?.kind() == "compound_statement" => true,
            "declaration" => false,
            _ => return None,
        };
        let result = text(&node.field("type")?);
        let decl = node.field("declarator")?;
        if !matches!(result, "void" | "bool" | "int" | "float" | "double")
            || decl.kind() != "function_declarator"
            || node.named_children().filter(|n| !n.is_extra()).count()
                != 2 + usize::from(definition)
            || decl.named_children().filter(|n| !n.is_extra()).count() != 2
        {
            return None;
        }
        let id = decl.field("declarator")?;
        let name = if path.is_empty() {
            qualified(id)?
        } else {
            if id.kind() != "identifier" {
                return None;
            }
            let mut name = path.to_vec();
            name.push(identifier(&id)?);
            name
        };
        let params = parameters(&decl.field("parameters")?)?;
        let function = functions
            .entry(name.clone())
            .or_default()
            .entry(params.clone())
            .or_insert_with(|| Function {
                result,
                bodies: Vec::new(),
            });
        if function.result != result {
            return None;
        }
        declarations
            .entry(name)
            .or_default()
            .entry(params)
            .or_insert_with(|| node.clone());
        if definition {
            function.bodies.push(Site { unit, node });
        }
    }
    Some(())
}
