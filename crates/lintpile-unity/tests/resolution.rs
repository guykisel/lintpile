use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::{Location, Span};
use lintpile_resolution::references::xml_task;
use lintpile_resolution::resolution::{Candidate, ProviderIndex, Resolution};
use lintpile_unity::references::{unity_script, ScriptGuid};

const GUID: &str = "abababababababababababababababab";

// Same thirteen snapshots for two independent kinds of keys. Each use stays
// fixed across edits to the provider inventory, including target switches.
fn replay<K: Clone + Ord>(
    key: &K,
    other: &K,
    sites: [Location; 3],
    query: impl Fn(&ProviderIndex<K, char>) -> Resolution<'_, char>,
    unsupported: impl Fn(&ProviderIndex<K, char>) -> Resolution<'_, char>,
) {
    let [a, b, moved] = sites;
    let index = |active: &str, visible: &str| {
        ProviderIndex::for_target(&active.chars().collect(), |&provider| {
            if !visible.contains(provider) {
                return None;
            }
            let (name, site) = match provider {
                'A' => (key, &a),
                'B' => (key, &b),
                'M' => (key, &moved),
                _ => (other, &a),
            };
            Some(vec![(name.clone(), site.clone())])
        })
    };
    let first = index("A", "A");
    let candidate = Candidate {
        provider: &'A',
        sites: std::slice::from_ref(&a),
    };
    assert_eq!(query(&first), Resolution::Unique(candidate));
    assert_eq!(
        query(&index("A", "")),
        Resolution::Incomplete {
            visible: None,
            unexamined: &BTreeSet::from(['A'])
        }
    );
    assert_eq!(query(&index("", "")), Resolution::Missing);
    assert_eq!(query(&index("A", "A")), query(&first));
    assert_eq!(
        query(&index("M", "M")),
        Resolution::Unique(Candidate {
            provider: &'M',
            sites: std::slice::from_ref(&moved)
        })
    );
    // Same visible record, not active on this target.
    assert_eq!(query(&index("", "A")), Resolution::Missing);
    let matches = BTreeMap::from([('A', vec![a.clone()]), ('B', vec![b.clone()])]);
    assert_eq!(
        query(&index("AB", "AB")),
        Resolution::Ambiguous {
            matches: &matches,
            unexamined: &BTreeSet::new()
        }
    );
    for missing in ['B', 'X'] {
        assert_eq!(
            query(&index(&format!("A{missing}"), "A")),
            Resolution::Incomplete {
                visible: Some(Candidate {
                    provider: &'A',
                    sites: std::slice::from_ref(&a)
                }),
                unexamined: &BTreeSet::from([missing])
            }
        );
    }
    assert_eq!(query(&index("X", "X")), Resolution::Missing);
    assert_eq!(
        query(&index("ABX", "AB")),
        Resolution::Ambiguous {
            matches: &matches,
            unexamined: &BTreeSet::from(['X'])
        }
    );
    assert_eq!(unsupported(&first), Resolution::Unsupported);
    assert_eq!(
        query(&first),
        Resolution::Unique(Candidate {
            provider: &'A',
            sites: std::slice::from_ref(&a)
        })
    );
}

#[test]
fn unity_scripts_keep_sidecar_sites() -> Result<(), &'static str> {
    let key = ScriptGuid::parse(GUID).ok_or("invalid test key")?;
    assert_eq!(ScriptGuid::parse(&GUID.to_uppercase()), Some(key));
    for invalid in [
        "",
        "123",
        "00000000000000000000000000000000",
        "+123456789abcdef0123456789abcdef",
    ] {
        assert_eq!(ScriptGuid::parse(invalid), None);
    }
    replay(
        &key,
        &ScriptGuid::parse("abababababababababababababababac").ok_or("invalid neighbor")?,
        ["Player.cs.meta", "Clone.cs.meta", "Moved/Player.cs.meta"]
            .map(|p| Location::file(p).with_span(Span::new(6, 38), None)),
        |scripts| unity_script(scripts, 11_500_000, GUID, 3),
        |scripts| unity_script(scripts, 23, GUID, 3),
    );
    let empty = ProviderIndex::for_target(&BTreeSet::<char>::new(), |_| None);
    assert_eq!(
        unity_script(&empty, 11_500_000, GUID, 2),
        Resolution::Unsupported
    );
    assert_eq!(
        unity_script(&empty, 11_500_000, "?", 3),
        Resolution::Unsupported
    );
    Ok(())
}

#[test]
fn xml_tasks_keep_registration_sites() {
    replay(
        &"Cook".to_owned(),
        &"CookExtra".to_owned(),
        ["Cook.cs", "Alternative.cs", "Moved/Cook.cs"]
            .map(|p| Location::file(p).with_span(Span::new(14, 18), None)),
        |tasks| xml_task(tasks, None, "Cook"),
        |tasks| xml_task(tasks, Some("urn:other"), "Cook"),
    );
}

#[test]
fn count_providers_not_sites_and_distinguish_an_empty_provider() {
    let sites = [Location::file("First.cs"), Location::file("Second.cs")];
    let mut visits = Vec::new();
    let tasks = ProviderIndex::for_target(&BTreeSet::from([1, 2]), |&provider| {
        visits.push(provider);
        Some(if provider == 1 {
            sites.clone().map(|site| ("Cook".to_owned(), site)).to_vec()
        } else {
            Vec::new()
        })
    });
    assert_eq!(
        xml_task(&tasks, Some(""), "Cook"),
        Resolution::Unique(Candidate {
            provider: &1,
            sites: &sites
        })
    );
    assert_eq!(xml_task(&tasks, None, "cook"), Resolution::Missing);
    assert_eq!(
        xml_task(&tasks, None, "other:Cook"),
        Resolution::Unsupported
    );
    assert_eq!(visits, [1, 2]);
}
