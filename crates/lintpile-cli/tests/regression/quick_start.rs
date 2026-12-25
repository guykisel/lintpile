//! Exercise just the two data blocks in the README, never its shell commands.
use super::*;

#[test]
fn readme_boundary_example() {
    let readme = include_str!("../../../../README.md").replace("\r\n", "\n");
    let block = |tag| {
        readme
            .split_once(tag)
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0
    };
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        block("`lintpile.toml`\n\n```toml\n"),
    )
    .unwrap();
    let assembly = block("`Game.Runtime.asmdef`\n\n```json\n");
    let check = |text: &str, exit| {
        fs::write(root.join("Game.Runtime.asmdef"), text).unwrap();
        let report: Value =
            serde_json::from_str(&run(root, &["check", "--format", "agent"], exit)).unwrap();
        report["findings"].clone()
    };
    let findings = check(assembly, 1);
    assert_eq!(findings.as_array().unwrap().len(), 1);
    assert_eq!(findings[0]["rule_id"], "arch/forbidden-dependency");
    assert_eq!(findings[0]["file"], "Game.Runtime.asmdef");
    assert_eq!(
        check(&assembly.replace(r#"["Game.Editor"]"#, "[]"), 0),
        serde_json::json!([])
    );
}
