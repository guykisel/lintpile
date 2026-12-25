// Only these settings use the tuple schemas below. A suffix alone does not
// distinguish engine redirects from unrelated game or plugin options.
pub(super) fn is_redirect_setting(section: &str, key: &str) -> bool {
    if section.eq_ignore_ascii_case("CoreRedirects") {
        return [
            "ClassRedirects",
            "EnumRedirects",
            "FunctionRedirects",
            "PackageRedirects",
            "PropertyRedirects",
            "StructRedirects",
        ]
        .iter()
        .any(|name| key.eq_ignore_ascii_case(name));
    }
    (section.eq_ignore_ascii_case("/Script/GameplayTags.GameplayTagsSettings")
        && key.eq_ignore_ascii_case("GameplayTagRedirects"))
        || (section.eq_ignore_ascii_case("/Script/Engine.Engine")
            && key.eq_ignore_ascii_case("ActiveGameNameRedirects"))
}

// The outer parentheses have already been removed. Only commas at depth
// zero end members. Walk once without recursion, retaining borrowed slices.
fn members(fields: &str) -> Option<Vec<&str>> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut chars = fields.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' if quoted => {
                chars.next()?;
            }
            '"' => quoted = !quoted,
            _ if quoted => (),
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                result.push(&fields[start..at]);
                start = at + 1;
            }
            _ => (),
        }
    }
    result.push(&fields[start..]);
    (!quoted && depth == 0).then_some(result)
}

/// Check field names in common redirect tuples. This is a syntax hint, not
/// validation of the referenced objects or a full Unreal property parser.
pub(super) fn redirect_error(key: &str, value: &str) -> Option<&'static str> {
    let Some(fields) = value.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
        return Some("wrap redirect fields in parentheses");
    };
    let Some(fields) = members(fields) else {
        return Some("balance redirect quotes and parentheses");
    };
    let field = |name: &str| {
        fields.iter().find_map(|member| {
            let (key, value) = member.split_once('=')?;
            (key.trim().eq_ignore_ascii_case(name) && !value.trim().is_empty())
                .then(|| value.trim())
        })
    };
    if key.eq_ignore_ascii_case("GameplayTagRedirects") {
        return (field("OldTagName").is_none() || field("NewTagName").is_none())
            .then_some("specify OldTagName and NewTagName");
    }
    if key.eq_ignore_ascii_case("ActiveGameNameRedirects") {
        return (field("OldGameName").is_none() || field("NewGameName").is_none())
            .then_some("specify OldGameName and NewGameName");
    }
    if field("OldName").is_none() {
        return Some("specify OldName");
    }
    let renamed = field("NewName").is_some();
    if key.eq_ignore_ascii_case("PackageRedirects") {
        let removed = field("Removed").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        return (renamed == removed).then_some("specify either NewName or Removed=true");
    }
    if key.eq_ignore_ascii_case("EnumRedirects") && field("ValueChanges").is_some() {
        return None;
    }
    (!renamed).then_some("specify NewName")
}

#[cfg(test)]
mod tests {
    use super::redirect_error;
    use crate::ini::{check_ini_file, RULE_INI_INVALID_REDIRECTOR};
    use lintpile_core::{FileContext, UnrealLinterConfig};

    #[test]
    fn only_known_section_and_key_pairs_select_a_redirect_schema() {
        let tags = "/Script/GameplayTags.GameplayTagsSettings";
        let engine = "/Script/Engine.Engine";
        for (section, key, old, new) in [
            ("CoreRedirects", "ClassRedirects", "OldName", "NewName"),
            ("CoreRedirects", "StructRedirects", "OldName", "NewName"),
            ("CoreRedirects", "FunctionRedirects", "OldName", "NewName"),
            ("CoreRedirects", "PropertyRedirects", "OldName", "NewName"),
            ("CoreRedirects", "PackageRedirects", "OldName", "NewName"),
            ("CoreRedirects", "EnumRedirects", "OldName", "NewName"),
            (tags, "GameplayTagRedirects", "OldTagName", "NewTagName"),
            (
                engine,
                "ActiveGameNameRedirects",
                "OldGameName",
                "NewGameName",
            ),
        ] {
            let bad = format!("+{}=({old}=Before)", key.to_ascii_lowercase());
            let other = if section == engine { tags } else { engine };
            let source = format!(
                "[/Script/Game.Options]\nFollowRedirects=true\n+{key}=({old}=Before)\n\
                 [{other}]\n+{key}=false\n\
                 [CoreRedirects]\nLogLevel=4\n+CustomRedirects=false\n\
                 [{}]\n!{key}=ClearArray\n+{key}=({old}=Before,{new}=After)\n{bad}\n",
                section.to_ascii_uppercase()
            );
            let path = "Config/DefaultEngine.ini";
            let ctx = FileContext::from_bytes(path.into(), path.into(), source.into_bytes());
            let hits = check_ini_file(&ctx, &UnrealLinterConfig::default());
            assert_eq!(hits.len(), 1, "{key}: {hits:?}");
            assert_eq!(hits[0].rule_id, RULE_INI_INVALID_REDIRECTOR);
            assert_eq!(
                ctx.snippet(hits[0].location.span.unwrap()),
                Some(bad.as_str())
            );
            assert!(hits[0].fix.is_none());
        }
    }

    #[test]
    fn only_outer_members_satisfy_redirect_fields() {
        for extra in [
            r#"Other=(A=1,NewName="New")"#,
            r#"Other="A,NewName=B""#,
            r#"Other="A\",NewName=B""#,
            "Other=((A=1),(X=2,NewName=B))",
        ] {
            let entry = format!(r#"+ClassRedirects=(OldName="Öld",{extra})"#);
            let source=format!("\u{feff}[CoreRedirects]\r\n{entry}\r\n+ClassRedirects=(OldName=Old,{extra},newNAME=New)\r\n");
            let ctx = FileContext::from_bytes(
                "DefaultEngine.ini".into(),
                "DefaultEngine.ini".into(),
                source.into_bytes(),
            );
            let hits = check_ini_file(&ctx, &UnrealLinterConfig::default());
            assert_eq!(hits.len(), 1, "{extra}");
            assert_eq!(hits[0].rule_id, RULE_INI_INVALID_REDIRECTOR);
            assert_eq!(
                ctx.snippet(hits[0].location.span.unwrap()),
                Some(entry.as_str())
            );
            assert!(hits[0].fix.is_none());
        }
        for good in [
            r#"(OldName="a,b",NewName="c(d)")"#,
            r#"(OldName="a\\",NewName=b)"#,
        ] {
            assert_eq!(redirect_error("ClassRedirects", good), None);
        }
        for bad in [
            r#"(OldName=a,NewName="b)"#,
            "(OldName=a,NewName=b,Extra=(C)",
            "(OldName=a),NewName=b)",
        ] {
            assert!(redirect_error("ClassRedirects", bad).is_some());
        }
    }
}
