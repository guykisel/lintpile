use typed_path::{
    Utf8Components, Utf8WindowsComponent as Component, Utf8WindowsComponents, Utf8WindowsPath,
    Utf8WindowsPrefix as Prefix,
};

fn disk_components(text: &str) -> Option<Utf8WindowsComponents<'_>> {
    let mut parts = Utf8WindowsPath::new(text).components();
    let (Some(Component::Prefix(prefix)), Some(Component::RootDir)) = (parts.next(), parts.next())
    else {
        return None;
    };
    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
        return None;
    }
    Some(parts)
}

// Local machine policy, not a test for every kind of Windows absolute path.
fn local_windows_path(raw: &str) -> bool {
    // Only collapse doubled separators for an escaped verbatim introducer.
    // Ordinary Windows components already tolerate repeated separators.
    let decoded;
    let path = if raw.starts_with(r"\\\\?\\") {
        decoded = raw.replace(r"\\", r"\");
        decoded.as_str()
    } else {
        raw
    };
    let Some(mut parts) = disk_components(path) else {
        return false;
    };
    let Some(Component::Normal(root)) = parts.next() else {
        return false;
    };
    if root.eq_ignore_ascii_case("Users") {
        return matches!(parts.next(), Some(Component::Normal(_)));
    }
    program_files_len(root) == Some(root.len())
}

// The optional architecture suffix is part of the component, not a second
// competing prefix. Unquoted tokens need this exception to whitespace splitting.
fn program_files_len(text: &str) -> Option<usize> {
    const NAME: &str = "Program Files";
    const ARCH: &str = " (x86)";
    let (name, rest) = text.split_at_checked(NAME.len())?;
    if !name.eq_ignore_ascii_case(NAME) {
        return None;
    }
    let has_arch = rest
        .get(..ARCH.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(ARCH));
    Some(if has_arch {
        NAME.len() + ARCH.len()
    } else {
        NAME.len()
    })
}

fn token_end(text: &str) -> usize {
    text.find(|ch: char| {
        ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | ')' | ']' | '>' | ',' | ';')
    })
    .unwrap_or(text.len())
}

// A verbatim prefix, mixed separators and redundant separators can all change
// where the first component starts. Ask the parser instead of counting bytes.
fn unquoted_root_end(text: &str) -> Option<usize> {
    let parts = disk_components(text)?;
    let rest = parts.as_str();
    Some(text.len() - rest.len() + program_files_len(rest)?)
}

fn candidate(line: &str, start: usize) -> &str {
    let rest = &line[start..];
    if let Some(quote @ ('"' | '\'' | '`')) = line[..start].chars().next_back() {
        if let Some((quoted, _)) = rest.split_once(quote) {
            // Do not absorb command-line options into the displayed path.
            let token = quoted
                .split([';', '\r', '\n', '\t'])
                .next()
                .unwrap_or_default();
            return token.split_once(" -").map_or(token, |(path, _)| path);
        }
    }
    let skip = unquoted_root_end(rest).unwrap_or(0);
    &rest[..skip + token_end(&rest[skip..])]
}

/// Extract source byte offsets without resolving or normalizing the reported text.
pub(super) fn find_machine_absolute_path(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut skip = 0;
    for (i, ch) in line.char_indices() {
        if i < skip {
            continue;
        }
        let rest = &line[i..];
        // Skip URI contents, not the rest of the line.
        if ch == ':' && rest.starts_with("://") {
            skip = i + token_end(rest);
            continue;
        }
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        let home = ch == '/' && (rest.starts_with("/home/") || rest.starts_with("/Users/"));
        let drive = ch.is_ascii_alphabetic()
            && bytes.get(i + 1) == Some(&b':')
            && matches!(bytes.get(i + 2), Some(b'/' | b'\\'));
        if !home && !drive && !rest.starts_with(r"\\") {
            continue;
        }
        let raw = candidate(line, i);
        let matched = if home {
            raw[1..]
                .split_once('/')
                .is_some_and(|(_, user)| !user.is_empty())
        } else {
            local_windows_path(raw)
        };
        if matched {
            return Some((i, i + raw.len()));
        }
        // A rejected quoted candidate might be an escape in a larger command.
        // Skip its prefix, not subsequent arguments in that string.
        skip = i + token_end(raw);
    }
    None
}
