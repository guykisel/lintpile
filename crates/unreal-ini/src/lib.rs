#![doc = include_str!("../README.md")]

use std::ops::Range;

/// Array operator prefix in Unreal-dialect INI files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IniOp {
    /// Plain assignment `Key=Value`.
    Set,
    /// `+Key=Value` (add if unique).
    AddUnique,
    /// `.Key=Value` (add unconditionally).
    AddAlways,
    /// `-Key=Value` (remove matching value).
    Remove,
    /// `!Key=ClearArray` (clear array).
    Clear,
}

/// One assignment. The key excludes its operator; the trimmed value is not decoded.
#[derive(Debug, Clone)]
pub struct IniEntry {
    pub section: String,
    pub op: IniOp,
    pub key: String,
    pub value: String,
    pub span: Range<usize>,
}

#[derive(Debug, Clone)]
pub struct IniSyntaxError {
    pub message: String,
    pub span: Range<usize>,
}

#[derive(Debug, Default)]
pub struct ParsedIni {
    pub entries: Vec<IniEntry>,
    pub errors: Vec<IniSyntaxError>,
}

/// Read assignments and errors in source order within each list. Ranges start
/// at the first non-whitespace byte and extend to the end of the physical
/// line, including trailing spaces but not its line ending.
/// Only named sections contribute entries. An empty header ends the prior
/// section; an unclosed header reports an error without changing section.
pub fn parse_unreal_ini(text: &str) -> ParsedIni {
    let mut parsed = ParsedIni::default();
    let mut current_section = None;
    // Preserve source byte offsets even when the first line starts with a BOM.
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut offset = text.len() - body.len();

    // lintpile-ignore-next-line[project/physical-line-syntax]: Each INI record is line-oriented.
    for raw_line in body.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let line_len = line.len();
        parse_ini_line(line, offset, line_len, &mut current_section, &mut parsed);
        offset += raw_line.len();
    }

    parsed
}

/// Return the text between the outer brackets of one header line, before
/// trimming the name. An empty name is distinct from a non-header. Strip a
/// document BOM before calling this on the first line.
pub fn section_header(line: &str) -> Option<&str> {
    let mut rest = line.trim_start().strip_prefix('[')?;
    let mut quoted = false;
    let mut chars = rest.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                chars.next();
            }
            '/' if !quoted && chars.as_str().starts_with('/') => {
                rest = &rest[..at];
                break;
            }
            _ => (),
        }
    }
    rest.trim_end().strip_suffix(']')
}

fn parse_ini_line<'a>(
    line: &'a str,
    line_start: usize,
    line_len: usize,
    current_section: &mut Option<&'a str>,
    parsed: &mut ParsedIni,
) {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed.starts_with(';')
        || trimmed.starts_with('#')
        || trimmed.starts_with("//")
    {
        return;
    }

    let leading = line.len().saturating_sub(line.trim_start().len());
    let span = line_start + leading..line_start + line_len;

    if trimmed.starts_with('[') {
        if let Some(section_name) = section_header(trimmed).map(str::trim) {
            // A closed header changes section even when its name is empty.
            // None means no header yet; an unclosed line leaves the state alone.
            *current_section = Some(section_name);
            if section_name.is_empty() {
                parsed.errors.push(IniSyntaxError {
                    message: "Empty INI section header `[]`".to_string(),
                    span,
                });
            }
        } else {
            parsed.errors.push(IniSyntaxError {
                message: if trimmed.contains(']') {
                    "INI section header must end with `]` before any // comment"
                } else {
                    "Unclosed INI section header (missing `]`)"
                }
                .to_string(),
                span,
            });
        }
        return;
    }

    let Some((raw_key, raw_val)) = trimmed.split_once('=') else {
        parsed.errors.push(IniSyntaxError {
            message: format!("Malformed INI line missing `=`: `{trimmed}`"),
            span,
        });
        return;
    };

    let Some(section) = *current_section else {
        parsed.errors.push(IniSyntaxError {
            message: format!(
                "INI key `{}` appears before any `[Section]` header",
                raw_key.trim()
            ),
            span,
        });
        return;
    };

    let (op, key_name) = split_unreal_op(raw_key.trim());
    if key_name.is_empty() {
        parsed.errors.push(IniSyntaxError {
            message: "INI entry has an empty key name".to_string(),
            span,
        });
        return;
    }

    // Keep local syntax errors, but do not supply unnamed entries to rules.
    if section.is_empty() {
        return;
    }
    parsed.entries.push(IniEntry {
        section: section.to_owned(),
        op,
        key: key_name.to_string(),
        value: raw_val.trim().to_string(),
        span,
    });
}

fn split_unreal_op(raw_key: &str) -> (IniOp, &str) {
    let mut chars = raw_key.chars();
    match chars.next() {
        Some('+') => (IniOp::AddUnique, chars.as_str().trim()),
        Some('.') => (IniOp::AddAlways, chars.as_str().trim()),
        Some('-') => (IniOp::Remove, chars.as_str().trim()),
        Some('!') => (IniOp::Clear, chars.as_str().trim()),
        _ => (IniOp::Set, raw_key),
    }
}
