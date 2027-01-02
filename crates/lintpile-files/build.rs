fn main() -> std::io::Result<()> {
    lintpile_discovery::native("src/native/metadata")?;
    lintpile_discovery::native("src/native/encoding")?;
    lintpile_discovery::native("src/native/text")
}
