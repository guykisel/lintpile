//! Advisory text only, after an exact lookup fails.

// Bound quadratic edit work on project-supplied catalogs. A partial search
// could hide a tie, so decline rather than rank just the first page.
const MAX_CANDIDATES: usize = 512;
const MAX_BYTES: usize = 128;

fn numbers(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
}

fn parts(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('/').map_or(0, |i| i + 1))
}

pub(super) fn hint<'a>(query: &str, names: impl Iterator<Item = &'a str>) -> String {
    if query.len() > MAX_BYTES {
        return String::new();
    }
    let (prefix, leaf) = parts(query);
    let len = leaf.chars().count();
    if len < 3 {
        return String::new();
    }
    // Robot Framework's length-dependent cutoff, applied to normalized
    // Damerau-Levenshtein similarity. Use integers for inclusive boundaries.
    let cutoff = (50 + 3 * len).min(85);
    let mut best = usize::MAX;
    let mut winner = None;
    for (i, name) in names.enumerate() {
        if i >= MAX_CANDIDATES || query == name {
            return String::new();
        }
        if name.len() > MAX_BYTES
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || "-_./".contains(c))
        {
            continue;
        }
        let (pack, candidate) = parts(name);
        if pack != prefix || !numbers(leaf).eq(numbers(candidate)) {
            continue;
        }
        let size = candidate.chars().count();
        let budget = len.max(size) * (100 - cutoff) / 100;
        if len.abs_diff(size) > budget {
            continue;
        }
        let distance = strsim::damerau_levenshtein(leaf, candidate);
        if distance > budget {
            continue;
        }
        if distance < best {
            best = distance;
            winner = Some(name);
        } else if distance == best {
            winner = None;
        }
    }
    winner.map_or_else(String::new, |name| format!("; related name: `{name}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_preserves_identity_and_requires_a_unique_nearest_name() {
        let suggest = |names: &[&str]| hint("a/café", names.iter().copied());
        assert_eq!(suggest(&["a/cafe", "a/cafè"]), "");
        assert_eq!(suggest(&["a/cafe", "a/café"]), "");
        assert_eq!(suggest(&["b/café", "a/Café"]), "; related name: `a/Café`");
        assert_eq!(suggest(&["a/cafe", "a/cafe"]), "");
        assert_eq!(hint("test", ["text", "tent", "tests"].into_iter()), "");
        assert_eq!(
            hint(
                "superjumper",
                ["suprjuper", "supejumper", "superjumer"].into_iter()
            ),
            ""
        );
        assert_eq!(
            hint("suprjuper", ["superjumper"].into_iter()),
            "; related name: `superjumper`"
        );
    }

    #[test]
    fn suggestion_ranks_only_eligible_candidates_regardless_of_order() {
        // Two edits pass at 14 characters, but not 12.
        for names in [
            ["abcdefghijklmn", "abcdefghijxy"],
            ["abcdefghijxy", "abcdefghijklmn"],
        ] {
            assert_eq!(
                hint("abcdefghijkl", names.into_iter()),
                "; related name: `abcdefghijklmn`"
            );
        }
        assert_eq!(
            hint(
                "abcdefghij",
                ["abcdefghxy", "abcdefghzz", "abcdefghik"].into_iter()
            ),
            "; related name: `abcdefghik`"
        );
    }

    #[test]
    fn suggestion_includes_the_limits_without_searching_a_partial_catalog() {
        let names = std::iter::repeat_n("other", MAX_CANDIDATES - 1).chain(["cat"]);
        assert_eq!(hint("cta", names), "; related name: `cat`");
        let query = "a".repeat(MAX_BYTES);
        let name = format!("{}b", &query[1..]);
        assert_eq!(
            hint(&query, [name.as_str()].into_iter()),
            format!("; related name: `{name}`")
        );
        // At the 85% cap exactly three edits out of twenty are eligible.
        assert_eq!(
            hint("abcdefghijklmnopqrst", ["abcdefghijklmnopqxyz"].into_iter()),
            "; related name: `abcdefghijklmnopqxyz`"
        );
    }

    #[test]
    fn suggestion_abstains_on_incompatible_or_excessive_input() {
        for (query, other) in [
            ("ab", "ac"),
            ("unreal-5-1", "unreal-5-2"),
            ("name", "name\n"),
            ("very-different", "unrelated"),
            ("a/b/one", "a/c/one"),
        ] {
            assert_eq!(hint(query, [other].into_iter()), "");
        }
        assert_eq!(
            hint(
                "demo",
                ["demos"].into_iter().chain(std::iter::repeat("other"))
            ),
            ""
        );
        let long = "a".repeat(MAX_BYTES + 1);
        assert_eq!(hint(&long, [&long[..MAX_BYTES]].into_iter()), "");
        assert_eq!(hint(&long[..MAX_BYTES], [long.as_str()].into_iter()), "");
    }
}
