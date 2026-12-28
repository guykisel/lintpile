//! Associate Unreal annotations with the next C++ declaration, never a line.
use std::collections::BTreeMap;

use lintpile_core::{Diagnostic, FileContext, Span, UnrealAliasesConfig};
use tree_sitter::Node;

use super::{
    emit_raw_uobject_member, emit_transient_gc_note, is_unreal_uobject_type_name, nodes, parse_cpp,
};

#[derive(Clone, Copy)]
enum Annotation {
    Type(TypeRole),
    Property { transient: bool },
    Boilerplate,
}

#[derive(Clone, Copy)]
enum TypeRole {
    GcOwner,
    Interface,
}

const INTERFACE: &str = "UINTERFACE";

pub(super) fn may_match(text: &str, aliases: &UnrealAliasesConfig) -> bool {
    text.contains(INTERFACE)
        || aliases
            .reflected_type_macros
            .iter()
            .any(|m| !m.is_empty() && text.contains(m))
}

fn annotation(word: &str, aliases: &UnrealAliasesConfig) -> Option<Annotation> {
    if aliases.reflected_type_macros.iter().any(|v| v == word) {
        return Some(Annotation::Type(TypeRole::GcOwner));
    }
    if aliases.property_macros.iter().any(|v| v == word) {
        return Some(Annotation::Property { transient: false });
    }
    match word {
        INTERFACE => Some(Annotation::Type(TypeRole::Interface)),
        "GENERATED_BODY" | "GENERATED_UCLASS_BODY" | "GENERATED_USTRUCT_BODY" | "UFUNCTION" => {
            Some(Annotation::Boilerplate)
        }
        _ => None,
    }
}

fn identifier(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "identifier" | "type_identifier" | "field_identifier"
    )
}

// Ignore parentheses inside string literal content and nested metadata.
fn arguments<'a>(tokens: &mut impl Iterator<Item = Node<'a>>, text: &str) -> Option<(usize, bool)> {
    let mut depth = 1;
    let mut transient = false;
    for token in tokens {
        match token.kind() {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return Some((token.end_byte(), transient));
                }
            }
            _ if depth == 1 && identifier(token) && &text[token.byte_range()] == "Transient" => {
                transient = true;
            }
            _ => {}
        }
    }
    None
}

// UE macros can make the C++ grammar recover an entire class as a function.
// Mask only recognized token ranges in a scratch copy. All original offsets,
// including those following UTF-8 macro arguments, remain valid.
fn annotations(
    root: Node<'_>,
    text: &str,
    aliases: &UnrealAliasesConfig,
) -> Option<(String, BTreeMap<usize, Annotation>)> {
    let mut tokens = nodes(root)
        .filter(|n| n.child_count() == 0 && !n.is_missing() && n.kind() != "comment")
        .peekable();
    let mut source = text.as_bytes().to_vec();
    let mut markers = BTreeMap::new();
    while let Some(name) = tokens.next() {
        if !identifier(name) || tokens.peek().is_none_or(|n| n.kind() != "(") {
            continue;
        }
        let word = &text[name.byte_range()];
        let Some(mut marker) = annotation(word, aliases) else {
            continue;
        };
        tokens.next();
        let (end, transient) = arguments(&mut tokens, text)?;
        let next = *tokens.peek()?;
        match &mut marker {
            Annotation::Type(TypeRole::Interface) if next.kind() != "class" => continue,
            Annotation::Property { transient: flag } => *flag = transient,
            Annotation::Type(_) | Annotation::Boilerplate => {}
        }
        source[name.start_byte()..end].fill(b' ');
        markers.insert(next.start_byte(), marker);
        if matches!(marker, Annotation::Type(_)) && matches!(next.kind(), "class" | "struct") {
            tokens.next();
            let export = *tokens.peek()?;
            if identifier(export) && text[export.byte_range()].ends_with("_API") {
                source[export.byte_range()].fill(b' ');
            }
        }
    }
    Some((String::from_utf8(source).ok()?, markers))
}

// A field behind an #if is still part of the class; this is lexical, not a
// claim about the active build. Never cross method or nested type boundaries.
fn owner(field: Node<'_>) -> Option<Node<'_>> {
    let mut body = field.parent()?;
    while body.kind().starts_with("preproc_") {
        body = body.parent()?;
    }
    if body.kind() != "field_declaration_list" {
        return None;
    }
    body.parent()
}

fn object_storage(ty: Node<'_>, text: &str) -> bool {
    let Some(name) = ty.child_by_field_name("name") else {
        return false;
    };
    match &text[name.byte_range()] {
        "TObjectPtr" => true,
        "TMap" | "TArray" | "TSet" => nodes(ty).any(|node| {
            node.kind() == "template_type"
                && node
                    .child_by_field_name("name")
                    .is_some_and(|id| &text[id.byte_range()] == "TObjectPtr")
        }),
        _ => false,
    }
}

fn pointer_type<'a>(field: Node<'_>, text: &'a str) -> Option<&'a str> {
    let declarator = field.child_by_field_name("declarator")?;
    let ty = field.child_by_field_name("type")?;
    let bare = if ty.kind() == "class_specifier" && ty.child_by_field_name("body").is_none() {
        ty.child_by_field_name("name")?
    } else {
        ty
    };
    let name = &text[bare.byte_range()];
    if ty.kind() == "template_type"
        && object_storage(ty, text)
        && declarator.kind() == "field_identifier"
    {
        return Some("TObjectPtr");
    }
    if declarator.kind() != "pointer_declarator"
        || declarator.child_by_field_name("declarator")?.kind() != "field_identifier"
        || !is_unreal_uobject_type_name(name)
    {
        return None;
    }
    Some(name)
}

pub(super) fn check(
    ctx: &FileContext,
    text: &str,
    root: Node<'_>,
    aliases: &UnrealAliasesConfig,
    recommend: bool,
    out: &mut Vec<Diagnostic>,
) {
    let Some((source, markers)) = annotations(root, text, aliases) else {
        return;
    };
    if !markers
        .values()
        .any(|marker| matches!(marker, Annotation::Type(_)))
    {
        return;
    }
    let Some(tree) = parse_cpp(&source) else {
        return;
    };
    let root = tree.root_node();
    if ctx
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("h"))
        && root.named_children(&mut root.walk()).any(|node| {
            matches!(node.kind(), "class_specifier" | "struct_specifier")
                && matches!(markers.get(&node.start_byte()), Some(Annotation::Type(_)))
                && node.child_by_field_name("body").is_some()
        })
    {
        super::generated::check(ctx, text, root, out);
    }
    for field in nodes(root).filter(|node| node.kind() == "field_declaration") {
        let Some(class) = owner(field) else {
            continue;
        };
        if !matches!(
            markers.get(&class.start_byte()),
            Some(Annotation::Type(TypeRole::GcOwner))
        ) || field.has_error()
            || field
                .named_children(&mut field.walk())
                .any(|n| n.kind() == "storage_class_specifier")
        {
            continue;
        }
        let Some(name) = pointer_type(field, text) else {
            continue;
        };
        let span = Span::new(field.start_byte(), field.end_byte());
        match markers.get(&field.start_byte()) {
            // rule-source: unreal/cpp-transient-gc-note tree
            Some(Annotation::Property { transient: true }) => {
                emit_transient_gc_note(ctx, span, name, out);
            }
            Some(Annotation::Property { transient: false }) => (),
            // rule-source: unreal/cpp-raw-uobject-member tree
            _ if name != "TObjectPtr" => {
                emit_raw_uobject_member(ctx, span, name, recommend, out);
            }
            _ => (),
        }
    }
}
