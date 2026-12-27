//! Opt-in trial for direct, file-backed integration test modules.
//! See docs/development.md for the Cargo metadata input and limits.
use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs, io};

use serde::Deserialize;
use tree_sitter::{Node, Parser};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    name: String,
    test: bool,
    #[serde(rename = "src_path")]
    source: PathBuf,
    #[serde(default, rename = "required-features")]
    required_features: Vec<String>,
}

#[derive(Default, PartialEq, Eq)]
enum Tests {
    #[default]
    None,
    Conditional,
    Present,
}

#[derive(Default)]
struct Source {
    tests: Tests,
    conditional: bool,
    modules: Vec<Module>,
}

impl Tests {
    fn record(&mut self, attrs: &[(&str, Node<'_>)]) {
        if attrs.iter().any(|(key, _)| *key == "test") {
            if !attrs.iter().any(|(key, _)| *key == "cfg") {
                *self = Tests::Present;
            } else if *self == Tests::None {
                *self = Tests::Conditional;
            }
        }
    }
}

struct Module {
    name: String,
    path: Option<PathBuf>,
    conditional: bool,
}

fn module(item: Node<'_>, attrs: &[(&str, Node<'_>)], text: &str) -> Result<Module> {
    if item.child_by_field_name("body").is_some() {
        return Err("inline module".into());
    }
    let name = item
        .child_by_field_name("name")
        .ok_or("missing module name")?;
    let mut path = None;
    let mut conditional = false;
    for &(key, attr) in attrs {
        if key == "cfg" {
            conditional = true;
        } else if key == "path" {
            let value = attr.child_by_field_name("value").ok_or("missing path")?;
            let literal = text[value.byte_range()]
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or("nonliteral path")?;
            if path.is_some()
                || literal.contains(['\\', '"'])
                || Path::new(literal)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err("ambiguous or nonlocal path".into());
            }
            path = Some(PathBuf::from(literal));
        } else {
            return Err("unsupported module attribute".into());
        }
    }
    Ok(Module {
        name: text[name.byte_range()].trim_start_matches("r#").to_owned(),
        path,
        conditional,
    })
}

fn parse(parser: &mut Parser, text: &str) -> Result<Source> {
    let tree = parser.parse(text, None).ok_or("parse cancelled")?;
    let root = tree.root_node();
    if root.has_error() {
        return Err("invalid syntax".into());
    }
    let mut source = Source::default();
    let mut attrs = Vec::new();
    let mut cursor = root.walk();
    for item in root.named_children(&mut cursor) {
        match item.kind() {
            "line_comment" | "block_comment" => continue,
            "attribute_item" | "inner_attribute_item" => {
                let attr = item.named_child(0).ok_or("missing attribute")?;
                let key = attr.named_child(0).ok_or("missing attribute name")?;
                let key = &text[key.byte_range()];
                if key == "cfg_attr" {
                    return Err("conditional attribute".into());
                }
                if item.kind() == "attribute_item" {
                    attrs.push((key, attr));
                } else {
                    source.conditional |= key == "cfg";
                }
                continue;
            }
            "function_item" => {
                source.tests.record(&attrs);
            }
            "mod_item" => {
                source.modules.push(module(item, &attrs, text)?);
            }
            "macro_invocation" | "expression_statement" => {
                return Err("possible generated module".into())
            }
            _ => {}
        }
        attrs.clear();
    }
    Ok(source)
}

fn collect(dir: &Path, parser: &mut Parser, files: &mut BTreeMap<PathBuf, Source>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err("symlink in suite".into());
        }
        if kind.is_dir() {
            collect(&path, parser, files)?;
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            let source = parse(parser, &fs::read_to_string(&path)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            files.insert(path, source);
        }
    }
    Ok(())
}

fn resolve(root: &Path, module: &Module, files: &BTreeMap<PathBuf, Source>) -> Result<PathBuf> {
    let dir = root.parent().ok_or("missing target directory")?;
    if let Some(path) = &module.path {
        return Ok(dir.join(path));
    }
    let flat = dir.join(format!("{}.rs", module.name));
    let nested = dir.join(&module.name).join("mod.rs");
    match (files.contains_key(&flat), files.contains_key(&nested)) {
        (true, false) => Ok(flat),
        (false, true) => Ok(nested),
        _ => Err(format!("missing or ambiguous module {}", module.name).into()),
    }
}

fn inventory(package: &Package) -> Result<ExitCode> {
    let dir = package
        .manifest_path
        .parent()
        .ok_or("missing crate directory")?
        .join("tests");
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
    let mut files = BTreeMap::new();
    if dir.symlink_metadata()?.is_symlink() {
        return Err("symlinked tests directory".into());
    }
    collect(&dir, &mut parser, &mut files)?;
    report(package, &dir, &files, &mut io::stdout().lock())
}

#[derive(Default)]
struct Routes {
    labels: Vec<String>,
    conditional: bool,
}

impl Routes {
    fn add(&mut self, label: String, conditional: bool) {
        self.labels.push(label);
        self.conditional |= conditional;
    }
}

fn registrations(
    package: &Package,
    dir: &Path,
    files: &BTreeMap<PathBuf, Source>,
) -> Result<BTreeMap<PathBuf, Routes>> {
    let mut owners = BTreeMap::<PathBuf, Routes>::new();
    for target in package
        .targets
        .iter()
        .filter(|t| t.kind.iter().any(|k| k == "test"))
    {
        let root = &target.source;
        let source = files
            .get(root)
            .ok_or("target outside tests or incomplete snapshot")?;
        let label = format!("{}:{}", target.name, root.strip_prefix(dir)?.display());
        let gated = !target.test || source.conditional || !target.required_features.is_empty();
        owners
            .entry(root.clone())
            .or_default()
            .add(label.clone(), gated);
        for module in &source.modules {
            let path = resolve(root, module, files)?;
            let leaf = files
                .get(&path)
                .ok_or_else(|| format!("missing module {}", path.display()))?;
            if !leaf.modules.is_empty() {
                return Err("nested module chain".into());
            }
            owners.entry(path).or_default().add(
                format!("{label}::{}", module.name),
                gated || module.conditional,
            );
        }
    }
    if owners.is_empty() {
        return Err("no integration test targets".into());
    }
    if files.values().all(|source| source.tests == Tests::None) {
        return Err("no supported test functions".into());
    }
    if files
        .iter()
        .any(|(path, source)| !source.modules.is_empty() && !owners.contains_key(path))
    {
        return Err("unreachable module chain".into());
    }

    Ok(owners)
}

fn report(
    package: &Package,
    dir: &Path,
    files: &BTreeMap<PathBuf, Source>,
    output: &mut impl io::Write,
) -> Result<ExitCode> {
    let owners = registrations(package, dir, files)?;
    let empty = Routes::default();
    let mut failed = false;
    let mut unknown = false;
    for (path, source) in files {
        if source.tests == Tests::None {
            continue;
        }
        let entry = owners.get(path).unwrap_or(&empty);
        let routes = &entry.labels;
        let status =
            if source.tests == Tests::Conditional || source.conditional || entry.conditional {
                unknown = true;
                "unknown"
            } else if routes.is_empty() {
                failed = true;
                "unregistered"
            } else if routes.len() > 1 {
                failed = true;
                "duplicate"
            } else {
                "single"
            };
        writeln!(
            output,
            "{status} {}: {routes:?}",
            path.strip_prefix(dir)?.display()
        )?;
    }
    Ok(ExitCode::from(if failed {
        1
    } else if unknown {
        2
    } else {
        0
    }))
}

fn run() -> Result<ExitCode> {
    let name = env::args().nth(1).ok_or("expected Cargo package name")?;
    let data: Metadata = serde_json::from_reader(io::stdin().lock())?;
    let mut packages = data.packages.iter().filter(|p| p.name == name);
    let package = packages.next().ok_or("unknown package")?;
    if packages.next().is_some() {
        return Err("ambiguous package".into());
    }
    inventory(package)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        eprintln!("unknown: {err}");
        ExitCode::from(2)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(a: &str, b: &str) -> Result<(ExitCode, String)> {
        let mut parser = Parser::new();
        parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
        let files = BTreeMap::from([
            (PathBuf::from("a.rs"), parse(&mut parser, a)?),
            (PathBuf::from("b.rs"), parse(&mut parser, b)?),
            (
                PathBuf::from("unit/physics.rs"),
                parse(&mut parser, "#[test] fn step() {}")?,
            ),
            (
                PathBuf::from("unit/helper.rs"),
                parse(&mut parser, "// #[test]\nfn step() {}")?,
            ),
        ]);
        let package = Package {
            name: "trial".into(),
            manifest_path: "Cargo.toml".into(),
            targets: ["a.rs", "b.rs"]
                .map(|path| Target {
                    kind: vec!["test".into()],
                    name: path.into(),
                    test: true,
                    source: path.into(),
                    required_features: Vec::new(),
                })
                .into(),
        };
        let mut out = Vec::new();
        let code = report(&package, Path::new(""), &files, &mut out)?;
        Ok((code, String::from_utf8(out)?))
    }

    #[test]
    fn ordinary_module_requires_one_source() -> Result<()> {
        let mut parser = Parser::new();
        parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
        let root = parse(&mut parser, "mod cases;")?;
        let module = &root.modules[0];
        let path = Path::new("tests/a.rs");
        let nested = PathBuf::from("tests/cases/mod.rs");
        let mut files = BTreeMap::from([(nested.clone(), Source::default())]);
        assert_eq!(resolve(path, module, &files)?, nested);
        files.insert("tests/cases.rs".into(), Source::default());
        assert!(resolve(path, module, &files).is_err());
        Ok(())
    }

    #[test]
    fn count_routes_not_roots() -> Result<()> {
        let module = r#"#[path="unit/physics.rs"] mod physics;"#;
        let (code, out) = trial("", "")?;
        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(out, "unregistered unit/physics.rs: []\n");
        assert_eq!(trial(module, "")?.0, ExitCode::SUCCESS);
        let (code, out) = trial(module, module)?;
        assert_eq!(code, ExitCode::FAILURE);
        assert!(out.contains("a.rs::physics") && out.contains("b.rs::physics"));
        let twice = format!("{module} {}", module.replace("mod physics", "mod second"));
        assert_eq!(trial(&twice, "")?.0, ExitCode::FAILURE);
        Ok(())
    }

    #[test]
    fn unresolved_ownership_is_not_a_defect() -> Result<()> {
        let module = r#"#[path="unit/physics.rs"] mod physics;"#;
        let conditional = format!("#[cfg(unix)] {module} #[cfg(not(unix))] {module}");
        assert_eq!(trial(&conditional, "")?.0, ExitCode::from(2));
        assert!(trial("generate!();", "").is_err());
        assert!(trial("mod missing;", "").is_err());
        assert!(trial(
            "#[cfg_attr(unix, path=\"unit/physics.rs\")] mod physics;",
            ""
        )
        .is_err());
        assert_eq!(
            trial(&format!("#![cfg(windows)] {module}"), "")?.0,
            ExitCode::from(2)
        );
        Ok(())
    }
}
