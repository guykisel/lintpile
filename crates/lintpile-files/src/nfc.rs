use std::collections::{BTreeMap, BTreeSet};

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{Diagnostic, Hint, Location, RuleCategory, Severity, WorkspaceContext};
use unicode_normalization::UnicodeNormalization;

use crate::{case_key, LINTER_NAME, RULE_CROSS_PLATFORM_PATH};

pub(super) fn check_collisions(
    ctx: &WorkspaceContext,
    case_checked: bool,
    diags: &mut Vec<Diagnostic>,
) {
    // At least one spelling in a collision changes under NFC. Index just those
    // spellings, then look up their already-normalized peers (which can be ASCII).
    let mut groups: BTreeMap<Utf8PathBuf, Vec<&Utf8Path>> = BTreeMap::new();
    for file in &ctx.files {
        let path = file.rel_path.as_str();
        if path.is_ascii() {
            continue;
        }
        let key: String = path.nfc().collect();
        if key != path {
            groups.entry(key.into()).or_default().push(&file.rel_path);
        }
    }
    if groups.is_empty() {
        return;
    }
    for file in &ctx.files {
        if let Some(paths) = groups.get_mut(&file.rel_path) {
            paths.push(&file.rel_path);
        }
    }
    for mut paths in groups.into_values() {
        paths.sort_unstable();
        paths.dedup();
        if case_checked {
            // A case finding already connects each lowercase group. Keep one
            // witness per group, not just the paths without a case finding.
            let mut seen = BTreeSet::new();
            paths.retain(|path| seen.insert(case_key(path)));
        }
        if paths.len() < 2 {
            continue;
        }
        // Fingerprint the sorted witnesses, not the shared NFC key or just
        // their count. NUL cannot occur in a path and protects trailing spaces
        // from the context fingerprint's trimming.
        let mut identity = String::from("NFC\0");
        for path in &paths {
            identity.push_str(&path.as_str().replace(std::path::MAIN_SEPARATOR, "/"));
            identity.push('\0');
        }
        let mut diag = Diagnostic::new(
            RULE_CROSS_PLATFORM_PATH,
            LINTER_NAME,
            Severity::Error,
            "Distinct paths become identical under Unicode NFC normalization",
            Location::file(paths[0]),
        )
        .with_context_fingerprint(&identity)
        .with_category(RuleCategory::Hygiene)
        .with_hint(Hint::new(
            "Rename the conflicting assets so their NFC names differ, then update references before packaging.",
        ));
        for other in &paths[1..] {
            diag = diag.with_related(Location::file(*other), "Same path after NFC normalization");
        }
        diags.push(diag);
    }
}

#[cfg(test)]
mod tests {
    use crate::{FilesLinter, RULE_CROSS_PLATFORM_PATH};
    use lintpile_core::{
        Confidence, FileMetadata, Linter, LintpileConfig, Severity, WorkspaceContext,
        WorkspaceFileSummary,
    };

    fn workspace(paths: &[&str]) -> WorkspaceContext {
        let files = paths
            .iter()
            .map(|&path| WorkspaceFileSummary {
                abs_path: path.into(),
                rel_path: path.into(),
                is_binary: true,
                size: 10,
                metadata: FileMetadata::default(),
            })
            .collect();
        WorkspaceContext::with_memory_fs(".".into(), files)
    }

    #[test]
    fn only_selected_canonical_peers_collide_when_enabled() {
        let ws = workspace(&[
            "Art/Café.png",
            "Art/Cafe\u{301}.png",
            "Art/Cafe.png",
            "Art/CAFÉ.png",
            "Art/1.png",
            "Art/①.png",
            "Other/Café.png",
        ]);
        let files = FilesLinter::new();
        let mut config = LintpileConfig::default();
        config.linters.files.check_case_collisions = false;
        assert_eq!(files.check_workspace(&ws, &config).len(), 0);
        config.linters.files.check_nfc_collisions = true;
        let findings = files.check_workspace(&ws, &config);
        assert_eq!(findings.len(), 1);
        let d = &findings[0];
        assert_eq!(d.rule_id, RULE_CROSS_PLATFORM_PATH);
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.confidence, Confidence::High);
        assert!(d.message.contains("NFC"));
        assert_eq!(d.location.path, "Art/Cafe\u{301}.png");
        assert_eq!(d.related.len(), 1);
        assert_eq!(d.related[0].location.path, "Art/Café.png");
        assert!(d.fix.is_none());
        let single = workspace(&["Art/Cafe\u{301}.png"]);
        assert_eq!(files.check_workspace(&single, &config).len(), 0);
    }

    #[test]
    fn nfc_allowance_tracks_original_spellings_not_just_count() {
        let mut config = LintpileConfig::default();
        config.linters.files.check_nfc_collisions = true;
        let fingerprint = |paths: &[&str]| {
            let hits = FilesLinter::new().check_workspace(&workspace(paths), &config);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].related.len(), paths.len() - 1);
            hits[0].fingerprint.clone()
        };
        let a = "Art/e\u{301}n\u{303}.txt";
        let b = "Art/e\u{301}ñ.txt";
        let c = "Art/éñ.txt";
        let pair = fingerprint(&[a, b]);
        let triple = fingerprint(&[a, b, c]);
        assert_ne!(pair, triple);
        assert_ne!(pair, fingerprint(&[a, c]));
        assert_eq!(triple, fingerprint(&[c, b, a]));
        #[cfg(windows)]
        assert_eq!(
            pair,
            fingerprint(&["Art\\e\u{301}n\u{303}.txt", "Art\\e\u{301}ñ.txt"])
        );
    }

    #[test]
    fn neither_original_needs_to_be_in_nfc() {
        let ws = workspace(&["Art/A\u{30a}/icon", "Art/\u{212b}/icon"]);
        let mut config = LintpileConfig::default();
        config.linters.files.check_nfc_collisions = true;
        let findings = FilesLinter::new().check_workspace(&ws, &config);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].location.path, "Art/A\u{30a}/icon");
        assert_eq!(findings[0].related[0].location.path, "Art/\u{212b}/icon");
    }

    #[test]
    fn case_overlap_keeps_an_nfc_witness_for_the_third_spelling() {
        let ws = workspace(&[
            "K", "\u{212a}", "\u{130}", "i\u{307}", "Å", "\u{212b}", "A\u{30a}",
        ]);
        let mut config = LintpileConfig::default();
        config.linters.files.check_nfc_collisions = true;
        let files = FilesLinter::new();
        let both = files.check_workspace(&ws, &config);
        assert_eq!(both.len(), 4);
        let nfc: Vec<_> = both.iter().filter(|d| d.message.contains("NFC")).collect();
        assert_eq!(nfc.len(), 1);
        assert_eq!(nfc[0].location.path, "A\u{30a}");
        assert_eq!(nfc[0].related.len(), 1);
        assert_eq!(nfc[0].related[0].location.path, "Å");
        config.linters.files.check_case_collisions = false;
        let only = files.check_workspace(&ws, &config);
        assert_eq!(only.len(), 2);
        assert!(only
            .iter()
            .any(|d| d.location.path == "K" && d.related[0].location.path == "\u{212a}"));
        assert!(only
            .iter()
            .any(|d| d.location.path == "A\u{30a}" && d.related.len() == 2));
    }
}
