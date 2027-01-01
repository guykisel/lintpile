//! Select only the declared fields. Keep token ranges even for escaped strings.
use ast_grep_language::{LanguageExt, SupportLang};
use camino::Utf8Path;
use lintpile_core::{
    config::{
        IdentifierField, IdentifierRecords, IdentifierReference, IdentifierRoot, ReferenceShape,
    },
    Span,
};

use crate::{
    literal_ids::script_language,
    node_has_error,
    schema_paths::{object, Json},
};

pub(super) type Values = Vec<(String, Span)>;

pub(super) struct Selector<'a> {
    pub path: &'a str,
    pub records: Option<&'a IdentifierRecords>,
    pub field: &'a str,
    optional: bool,
    shape: ReferenceShape,
}

impl<'a> From<&'a IdentifierField> for Selector<'a> {
    fn from(source: &'a IdentifierField) -> Self {
        Self {
            path: &source.path,
            records: source.records.as_ref(),
            field: &source.field,
            optional: false,
            shape: ReferenceShape::Scalar,
        }
    }
}

impl<'a> From<&'a IdentifierReference> for Selector<'a> {
    fn from(source: &'a IdentifierReference) -> Self {
        Self {
            path: &source.path,
            records: source.records.as_ref(),
            field: &source.field,
            optional: source.optional,
            shape: source.shape,
        }
    }
}

fn elements<'a, 'tree: 'a>(
    node: &'a Json<'tree>,
) -> Option<impl Iterator<Item = Json<'tree>> + 'a> {
    (node.kind() == "array").then(|| node.children().filter(ast_grep_core::Node::is_named))
}

fn json_rows<'a>(top: Json<'a>, records: Option<&IdentifierRecords>) -> Option<Vec<Json<'a>>> {
    let (parents, children) = match records {
        None => return Some(vec![top]),
        Some(IdentifierRecords::Named(key)) => (Some(key), None),
        Some(IdentifierRecords::Root {
            root: IdentifierRoot::Array,
        }) => (None, None),
        Some(IdentifierRecords::Nested { parents, children }) => (parents.as_ref(), Some(children)),
    };
    let array = match parents {
        Some(key) => object(&top)?.remove(key)?,
        None => top,
    };
    let parents = elements(&array)?;
    let Some(key) = children else {
        return Some(parents.collect());
    };
    let mut rows = Vec::new();
    for parent in parents {
        let child = object(&parent)?.remove(key)?;
        rows.extend(elements(&child)?);
    }
    Some(rows)
}

impl Selector<'_> {
    pub fn data(&self, text: &str) -> Option<Values> {
        match Utf8Path::new(self.path).extension()? {
            "json" => self.json(text),
            "toml" => self.toml(text),
            _ => None,
        }
    }

    fn json(&self, text: &str) -> Option<Values> {
        // Tree-sitter recovers invalid JSON and even accepts multiple documents.
        serde_json::from_str::<serde_json::Value>(text).ok()?;
        let tree = SupportLang::Json.ast_grep(text);
        let root = tree.root();
        if node_has_error(&root) {
            return None;
        }
        let rows = json_rows(root.child(0)?, self.records)?;
        let mut values = Values::new();
        for row in &rows {
            let Some(value) = object(row)?.remove(self.field) else {
                if self.optional {
                    continue;
                }
                return None;
            };
            let mut push = |node: &Json<'_>| {
                let range = node.range();
                values.push((
                    serde_json::from_str::<String>(&node.text()).ok()?,
                    Span::new(range.start, range.end),
                ));
                Some(())
            };
            match self.shape {
                ReferenceShape::Scalar => push(&value)?,
                ReferenceShape::List => {
                    for item in elements(&value)? {
                        push(&item)?;
                    }
                }
            }
        }
        Some(values)
    }

    fn toml(&self, text: &str) -> Option<Values> {
        let doc = toml_edit::ImDocument::parse(text).ok()?;
        let mut values = Values::new();
        let mut push = |value: &toml_edit::Value| {
            let range = value.span()?;
            values.push((
                value.as_str()?.to_owned(),
                Span::new(range.start, range.end),
            ));
            Some(())
        };
        let mut field = |row: &toml_edit::Table| {
            let Some(item) = row.get(self.field) else {
                return self.optional.then_some(());
            };
            match self.shape {
                ReferenceShape::Scalar => push(item.as_value()?),
                ReferenceShape::List => item.as_array()?.iter().try_for_each(&mut push),
            }
        };
        match self.records {
            Some(IdentifierRecords::Named(key)) => doc
                .as_table()
                .get(key)?
                .as_array_of_tables()?
                .iter()
                .try_for_each(field)?,
            Some(IdentifierRecords::Root { .. } | IdentifierRecords::Nested { .. }) => return None,
            None => field(doc.as_table())?,
        }
        Some(values)
    }
}

pub(super) fn calls(
    text: &str,
    path: &str,
    functions: &[&str],
    apis: &[&str],
    cache: &lintpile_core::script::ScriptCalls,
) -> Option<Values> {
    let rows = lintpile_syntax::script::project(cache, script_language(path)?, text, apis)?;
    let mut values = Vec::new();
    for row in rows
        .iter()
        .filter(|r| r.statement && functions.contains(&apis[r.api]))
    {
        if let Some((token, content)) = row.literal {
            values.push((text[content.start..content.end].to_owned(), token));
        }
    }
    Some(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_statements_keep_only_direct_catalog_calls() {
        for (path, comment) in [("menu.py", "# café\n"), ("menu.js", "/* café */")] {
            let extract = |source: &str| {
                calls(
                    source,
                    path,
                    &["flags.get"],
                    &["flags.get"],
                    &lintpile_core::script::ScriptCalls::default(),
                )
            };
            let call = "flags.get('missing')";
            for source in [format!("({call});"), format!("(({comment}{call}));")] {
                let start = source.find("'missing'").unwrap();
                assert_eq!(
                    extract(&source),
                    Some(vec![(
                        "missing".to_owned(),
                        Span::new(start, start + "'missing'".len())
                    )]),
                    "{path}: {source}"
                );
            }
            for source in [
                "(flags.get(key))",
                "(wrap(flags.get('missing')))",
                "(flags.get('missing'), 0)",
                "(flags.get('missing')), 0",
                "flags.get('missing'), 0",
            ] {
                assert_eq!(extract(source), Some(vec![]), "{path}: {source}");
            }
            assert_eq!(extract("(flags.get('missing')"), None);
        }
    }
}
