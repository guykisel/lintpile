//! Build-time discovery in trusted pack sources only. Never walk a scanned project.
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

fn sources(dir: &str, extensions: &[&str]) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|ext| extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
        {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(io::Error::other(format!(
                "expected regular rule file: {}",
                path.display()
            )));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("rule filenames must be UTF-8"))?;
        names.push(name);
    }
    names.sort();
    if names.is_empty() {
        return Err(io::Error::other(format!("no rules in {dir}")));
    }
    Ok(names)
}

fn write(dir: &str, output: &str, source: &[u8]) -> io::Result<()> {
    // Watch membership, not just the files that existed on the previous build.
    println!("cargo::rerun-if-changed={dir}");
    let out = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("expected Cargo OUT_DIR"))?;
    fs::write(PathBuf::from(out).join(output), source)
}

/// Only direct children are published. Fixtures and helper directories are not packs.
pub fn yaml(dir: &str, prefix: &str) -> io::Result<()> {
    let mut source = b"&[\n".to_vec();
    for name in sources(dir, &["yaml", "yml"])? {
        let origin = format!("{prefix}/{name}");
        let path = format!("/{dir}/{name}");
        writeln!(
            source,
            r#"({origin:?}, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), {path:?}))),"#
        )?;
    }
    source.push(b']');
    write(dir, "rules.rs", &source)
}

/// Emit ordinary modules and an ordered expression. The owning pass supplies
/// the type of `RULE`; a missing declaration or wrong input fails compilation.
/// Each sibling pass gets its own `native-<directory>.rs` in `OUT_DIR`.
pub fn native(dir: &str) -> io::Result<()> {
    let root = env::current_dir()?.join(dir);
    let mut source = Vec::new();
    let mut rules = Vec::new();
    for (i, name) in sources(dir, &["rs"])?.iter().enumerate() {
        let path = root.join(name);
        let path = path
            .to_str()
            .ok_or_else(|| io::Error::other("expected UTF-8 source directory"))?;
        writeln!(source, "#[path = {path:?}] mod rule_{i};")?;
        rules.push(format!("rule_{i}::RULE"));
    }
    writeln!(
        source,
        "const RULES: &[Declaration] = &[{}];",
        rules.join(",")
    )?;
    let pass = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::other("expected a named native pass directory"))?;
    write(dir, &format!("native-{pass}.rs"), &source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_membership_tracks_additions_and_removal_without_fixtures() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().to_str().unwrap();
        let yaml = || sources(dir, &["yaml", "yml"]);
        fs::create_dir(root.path().join("tests"))?;
        for name in ["tests/fixture.yaml", "rule.yaml.bak", "lib.rs"] {
            fs::write(root.path().join(name), "")?;
        }
        assert!(yaml().is_err());
        fs::write(root.path().join("z.yaml"), "")?;
        fs::write(root.path().join("a.YML"), "")?;
        assert_eq!(yaml()?, ["a.YML", "z.yaml"]);
        fs::remove_file(root.path().join("a.YML"))?;
        assert_eq!(yaml()?, ["z.yaml"]);
        Ok(())
    }
}
