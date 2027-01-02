//! Offline only. Supply explicit UTF-8 Rust files, one spelling per path.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::LineIndex;
use lintpile_syntax::rust_decisions::Decisions;
use std::{collections::BTreeMap, env, fs, io};

fn main() -> io::Result<()> {
    let mut decisions = Decisions::default();
    let mut files = BTreeMap::new();
    for path in env::args().skip(1) {
        let text = fs::read_to_string(&path)?;
        let tree = SupportLang::Rust.ast_grep(&text);
        if !decisions.add(&path, &tree.root()) {
            return Err(io::Error::other(format!(
                "duplicate or invalid Rust input: {path}"
            )));
        }
        files.insert(path, (LineIndex::new(&text), text));
    }
    if files.len() < 3 {
        return Err(io::Error::other(
            "supply at least three independent Rust files",
        ));
    }
    let groups = decisions.groups(3);
    println!(
        "Files: {}; candidates (syntax only): {}",
        files.len(),
        groups.len()
    );
    for group in groups {
        println!("\n{} files", group.len());
        for (path, spans) in group {
            let (index, text) = &files[&path];
            for span in spans {
                let at = index.line_col(text, span.start);
                println!(
                    "{path}:{}:{} {:?}",
                    at.line,
                    at.column,
                    &text[span.start..span.end]
                );
            }
        }
    }
    Ok(())
}
