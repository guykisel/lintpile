use camino::Utf8Path;
use lintpile_core::FileContext;
use serde_json::Value;

pub fn is_localization_path(path: &Utf8Path) -> bool {
    if !matches!(path.extension(), Some("archive" | "manifest")) {
        return false;
    }
    let path = path.as_str().replace('\\', "/");
    path.starts_with("Content/Localization/") || path.contains("/Content/Localization/")
}

// Recognize the envelope, not the validity of translations or the engine version.
// Do not substitute decoded text into FileContext: offsets refer to original bytes.
pub fn is_utf16_unreal_localization(ctx: &FileContext) -> bool {
    let Some(bytes) = ctx.bytes.strip_prefix(&[0xff, 0xfe]) else {
        return false;
    };
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() || !is_localization_path(&ctx.rel_path) {
        return false;
    }
    let units = pairs.iter().copied().map(u16::from_le_bytes);
    let Ok(text) = char::decode_utf16(units).collect::<Result<String, _>>() else {
        return false;
    };
    let Ok(root) = lintpile_core::json::Object::parse(&text) else {
        return false;
    };
    root.member("FormatVersion")
        .unique()
        .is_some_and(Value::is_u64)
        && root
            .member("Namespace")
            .unique()
            .is_some_and(Value::is_string)
        && ["Children", "Subnamespaces"]
            .iter()
            .any(|name| root.member(name).unique().is_some_and(Value::is_array))
}
