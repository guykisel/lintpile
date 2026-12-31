//! Closed, side-effect-free subset of `BuildGraph` conditions. Parse expanded
//! text, not a tree of placeholders: a substitution can introduce operators.

pub(super) fn evaluate(text: &str) -> Option<bool> {
    let mut input = text.trim();
    if input.is_empty() {
        return Some(true);
    }
    if !input.is_ascii() {
        return None;
    }
    let value = expression(&mut input, 16)?;
    input.trim().is_empty().then_some(value)
}

pub(super) fn boolean(value: &str) -> Option<bool> {
    if value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

fn consume(input: &mut &str, prefix: &str) -> bool {
    if let Some(rest) = input.trim_start().strip_prefix(prefix) {
        *input = rest;
        true
    } else {
        false
    }
}

fn word<'a>(input: &mut &'a str) -> &'a str {
    let text = input.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(text.len());
    let (token, rest) = text.split_at(end);
    *input = rest;
    token
}

fn keyword(input: &mut &str, expected: &str) -> bool {
    let mut tail = *input;
    if word(&mut tail).eq_ignore_ascii_case(expected) {
        *input = tail;
        true
    } else {
        false
    }
}

// Always consume both sides. Unknown functions or malformed operands must
// not disable a subtree even when a Boolean shortcut could decide the value.
fn expression(input: &mut &str, depth: u8) -> Option<bool> {
    let mut value = conjunction(input, depth)?;
    while keyword(input, "or") {
        value |= conjunction(input, depth)?;
    }
    Some(value)
}

fn conjunction(input: &mut &str, depth: u8) -> Option<bool> {
    let mut value = comparison(input, depth)?;
    while keyword(input, "and") {
        value &= comparison(input, depth)?;
    }
    Some(value)
}

fn comparison(input: &mut &str, depth: u8) -> Option<bool> {
    let lhs = scalar(input, depth)?;
    if consume(input, "==") {
        Some(lhs.eq_ignore_ascii_case(scalar(input, depth)?))
    } else if consume(input, "!=") {
        Some(!lhs.eq_ignore_ascii_case(scalar(input, depth)?))
    } else {
        boolean(lhs)
    }
}

fn scalar<'a>(input: &mut &'a str, depth: u8) -> Option<&'a str> {
    *input = input.trim_start();
    let value = match input.chars().next()? {
        '(' => {
            *input = &input[1..];
            let value = expression(input, depth.checked_sub(1)?)?;
            consume(input, ")").then_some(value)?
        }
        '!' => {
            *input = &input[1..];
            !boolean(scalar(input, depth.checked_sub(1)?)?)?
        }
        quote @ ('\'' | '"') => {
            let (literal, rest) = input[1..].split_once(quote)?;
            *input = rest;
            return Some(literal);
        }
        c if c.is_ascii_alphabetic() || c == '_' => return Some(word(input)),
        _ => return None,
    };
    Some(if value { "true" } else { "false" })
}

#[cfg(test)]
mod tests {
    use super::evaluate;

    #[test]
    fn precedence_and_complete_consumption() {
        for text in [
            "",
            "true Or false and false",
            "'Win64' == WIN64",
            "!('a' != 'A')",
        ] {
            assert_eq!(evaluate(text), Some(true), "{text}");
        }
        for text in ["(true or false) AND false", "!true", "'false'", "A == ''"] {
            assert_eq!(evaluate(text), Some(false), "{text}");
        }
        for text in [
            "false andfalse",
            "false ortrue",
            "false and Exists('X')",
            "false and",
            "false == true == false",
            "(false",
            "'false",
            "!!",
            "$(Missing)",
            "1 < 2",
        ] {
            assert_eq!(evaluate(text), None, "{text}");
        }
        assert_eq!(evaluate(&format!("{}false", "!".repeat(4096))), None);
    }
}
