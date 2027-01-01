# Reviewing player-facing language before release

Research and proposed checks, 2026-12-23. No detector, word list or model is bundled. The immediate goal is to catch unintended language in authored content while an editor or translator can still fix it. Live chat moderation is a separate problem.

## Start with what the player will read

Editorial review covers visible text. A separate [release check](#what-can-players-receive-before-announcement) covers everything delivered to a client, including unused strings and configuration.

A string in a menu, a line spoken by a villain and a translator's comment can contain the same term and need three different outcomes. Identify the audience, locale and content type before matching. Start with changed UI strings and subtitles, including the source language. Scan the complete selected catalog before release and after a policy change.

| Evidence | Suggested result |
|---|---|
| Whole term or phrase explicitly prohibited by a studio for this locale and UI surface | Flag the exact occurrence. Allow blocking only under a reviewed policy with confirmed scope. |
| Possible profanity in dialogue, quotation, historical text or reclaimed usage | Route to a local reviewer with context. Do not infer intent from a word alone. |
| Fuzzy, transliterated, hidden by markup or visually similar match | Explain the transformation and request review. Keep optional and advisory. |
| Translator note, source identifier or developer comment | Exclude from the player-facing rule. Apply separate repository policy only if requested. |
| Missing locale, unknown shipping status, stale compiled catalog or unsupported parser | Report the coverage gap. Never claim all shipped text passed. |

Use private, versioned lexicons with locale, audience, content surface, rationale and severity. Distinguish a sensitive-language review from an exact style-guide violation. Treat exceptions as approvals for a particular entry, locale, variant, policy and text revision. Reopen review after a change and retain a reason. Avoid broad global exceptions and automatic rewriting.

## Evidence from the two projects

[BadWords](https://github.com/FlacSy/BadWords/tree/48e2827b6ff77177a6b353e94ca3999f39e4a82c) separates dictionary matching from optional toxicity scoring. Its most useful engineering practice is measuring the additional false alarms each detector introduces. With all supported languages enabled, its README reports 5,658 hits among 73,302 English dictionary words for the aggressive profile, compared with zero for the default on that test.

**The denominator matters.** The [report generator](https://github.com/FlacSy/BadWords/blob/48e2827b6ff77177a6b353e94ca3999f39e4a82c/rust/badwords-core/src/bin/fp_report.rs#L70-L90) first removes words the filter already recognizes. The [regression test](https://github.com/FlacSy/BadWords/blob/48e2827b6ff77177a6b353e94ca3999f39e4a82c/rust/badwords-core/tests/false_positives.rs#L13-L64) also notes that some inflections remain. This is evidence of incremental noise from broader detectors. It cannot establish zero false positives in dialogue, names or translations. The figures are author-reported and were not reproduced here.

[Matcher's design](https://github.com/Lips7/Matcher/blob/20577f962cc183b75ccdaeb11d9f4fecd515c22a/DESIGN.md) groups terms by transformation, shares repeated work and supports projecting results onto the original UTF-8 bytes. Its [logical matching](https://github.com/Lips7/Matcher/tree/20577f962cc183b75ccdaeb11d9f4fecd515c22a) also suggests a useful separation between finding literal candidates and evaluating conditions. Keep conditions within one message and selected variant. A harmless term elsewhere in a file should never suppress a match in another entry.

## Shared analysis pipeline

1. **Extract records.** Retain catalog, stable key, locale, content surface, source revision, variant, origin range and evidence of inclusion in a target. Preserve original bytes. Resolve fallback cultures according to the engine's settings. Multiple locales sharing a fallback should link to one source finding with affected targets.
2. **Construct visible text.** Decode escapes with a format-aware parser. Handle markup, plurals and substitutions separately. A style tag can interrupt a visible word. A dynamic player name is an unknown value, not an empty string. Never join unrelated messages or mutually exclusive plural branches. Bound expansion and report incomplete coverage.
3. **Compare conservatively.** Start with canonical normalization and locale-appropriate case and word boundaries. [Unicode UAX 15](https://unicode.org/reports/tr15/) explains distinctions lost by compatibility normalization. [UAX 29](https://www.unicode.org/reports/tr29/) describes language tailoring, especially for scripts where whitespace alone is insufficient. Put compatibility folding, lookalike matching and transliteration in separately measured profiles. Do not remove accents or collapse scripts globally.
4. **Recover original locations.** Carry range mappings through unescaping, markup removal and normalization. Multiple output characters may represent one source span and vice versa. Report disjoint spans or the containing entry when an exact range is unavailable. Never apply normalized offsets directly to the source.
5. **Evaluate and explain.** Use shared literal matching where appropriate, retaining all owners of overlapping terms. Apply locale, boundary, phrase, contextual and exception rules afterward. Return entry key, locale, matched policy ID, reason and review location. Keep raw terms, dialogue and private identifiers out of shared telemetry. Restrict automated CI comments to the minimum needed for review.

This same extraction layer can flag internal project names, placeholder copy, unsupported formatting tokens, missing translations and inconsistent terminology. Placeholder checks should compare the format's argument contract while permitting legitimate argument reordering. Keep separate rule IDs and severities for each problem.

## Thai wrapping and protected compounds

A studio workflow inserts U+200B ZERO WIDTH SPACE into Thai translations to give Unity places to wrap while keeping compounds intact. [Unicode line breaking](https://unicode.org/reports/tr14/) defines a break opportunity here. The [Unity TextCore parser](https://github.com/Unity-Technologies/UnityCsReference/blob/0b5e4793185fd48e2c5971e0975df8005981fd96/Modules/TextCoreTextEngine/Managed/TextGenerator/TextGeneratorParsing.cs#L1595-L1673) recognizes it in wrap handling. Lintpile's [file-level Unicode rule](../crates/lintpile-files/src/native/text/10_bidi.rs) does not prohibit U+200B. Preserve that distinction.

Treat grapheme boundaries, word segmentation and preferred line breaks as separate questions. [ICU](https://unicode-org.github.io/icu/userguide/boundaryanalysis/) provides different iterators and dictionary support for Thai. [W3C's line-breaking examples](https://www.w3.org/International/articles/typography/linebreak.en) explain why segmentation of compounds can be ambiguous. A translator-approved glossary can forbid a break that a general segmenter allows.

1. Decode a single display variant, record each hint's original span and remove only the wrap hints under test from a temporary view. Otherwise a hint can create the very boundary being tested. Keep joiners, non-joiners and other meaningful controls intact.
2. Check each projected position against [extended grapheme boundaries](https://www.unicode.org/reports/tr29/), protected glossary spans, markup and format placeholders. Flag a definite split inside a cluster or protected span. Treat dictionary disagreements and missing opportunities as advisory. Do not require hints when the renderer already handles the locale.
3. For example, if a translator protects the compound รถไฟ, reject a hint between รถ and ไฟ for that entry. This is a sample glossary decision, not a universal rule of Thai. Test a valid neighboring break, a hint between a Thai base and tone mark, repeated hints and a placeholder. Preserve source byte positions after normalization.
4. If generation is requested, produce a separate derived catalog, preserve approved manual choices and verify a second run is byte-identical. Compare actual wrapping at representative UI widths and accessibility scales with the project's font, fallback fonts and text component. A static check cannot prove the label fits.

Use separate comparison views for layout and language policy. A legitimate wrap hint should neither create a new lexical word automatically nor hide a prohibited phrase. Keep the original translation intact.

## Engine inputs

- [Unreal localization](https://dev.epicgames.com/documentation/en-us/unreal-engine/localization-overview-for-unreal-engine) exposes source and per-culture data through PO and archives. Compare source and translations with evidence that the staged LocRes files were rebuilt. Scanning a PO alone cannot verify a packaged build.
- [Unity Localization CSV](https://docs.unity3d.com/Packages/com.unity.localization@1.5/manual/CSV.html) can include separate comments. Map locale columns explicitly, preserve stable IDs and test quoted multiline cells.
- [Godot gettext](https://docs.godotengine.org/en/4.5/tutorials/i18n/localization_using_gettext.html) supports contexts and plural forms. Use both in finding identity. Start with a shared PO reader and engine-specific mapping.
- [Private engine exporters](studio-extensions.md) can provide the same records from proprietary dialogue, subtitle or quest databases. Voice audio, text baked into images and dynamically generated content need separate coverage.

## What can players receive before announcement?

Treat everything delivered to a player as potentially public. A disabled event can still ship its title, artwork filenames, achievement text and reward identifiers. A hidden menu controls presentation. Release approval should govern when those details may first reach a client, which can be earlier than the playable date.

Use studio-provided build inventories, deployment previews and synthetic client responses. Include base installs, optional downloads, patch catalogs, localization fallbacks, bundled defaults and remote settings. For each release channel, region, locale and audience variant, compare the earliest planned delivery of each content ID with its approved disclosure time. Check keys, filenames and metadata alongside visible values. Use a fixed evaluation time and record the snapshot revision so CI can reproduce the decision.

- [Firebase Remote Config](https://firebase.google.com/docs/remote-config/parameters/client) documents that players can access defaults and fetched parameters available to their app instance.
- [Unity Remote Config](https://docs.unity.com/en-us/remote-config/how-does-remote-config-work) delivers settings based on contextual conditions. Exercise the default and overridden responses separately.
- [PlayFab Title Data](https://learn.microsoft.com/en-us/gaming/playfab/live-service-management/game-configuration/titledata/) distinguishes client data from internal service data. Exclude internal-only records when the proposed client payload omits them.

**Example.** An event opens Friday and can be announced Thursday. A Tuesday client configuration includes its localized name alongside a disabled flag. Report the Tuesday delivery against the Thursday approval. A Thursday preload after approval should pass even if the flag stays disabled. Include negative controls for server-only data, approved teasers and unrelated IDs. Treat missing delivery evidence as incomplete coverage.

Run this check before every content publication, including configuration-only changes between binary releases. Block confirmed early delivery under explicit studio policy. Route possible codenames to editorial review. Keep embargoed names, values and dates out of public CI summaries and telemetry. Use a private record reference for the release owner.

## Acceptance tests without offensive fixtures

Use the invented restricted term `dax` in a synthetic English UI policy. These are test cases for matching semantics, not a proposed vocabulary.

| Case | Expected outcome |
|---|---|
| A menu label reads “Dax!” | One whole-word finding on the original label |
| A character is named “Daxter” | No substring finding |
| A translator note contains the term and the translation is clean | No player-facing finding |
| A reviewed dialogue line uses the term | Approval applies only to that line and revision |
| The visible label is split across styling tags | Locate the original fragments or report the containing entry |
| Two unrelated strings end in “da” and start with “x” | No cross-entry match |
| The term occurs in one plural branch or one translated variant | Identify that variant without flagging siblings |
| Two visually similar strings differ by combining marks or full-width forms | Verify the intended profile and original UTF-8 location separately |

Use an independently labeled holdout including ordinary names, compounds, dialects, quotations and genuine positive examples reviewed by speakers of each locale. Split by message family to avoid near duplicates across train and test sets. Track precision, recall, false alarms per 10,000 reviewed clean entries, unavailable coverage and review time by locale and surface. Show denominators. Repeat on lexicon or normalization changes. Follow [HateCheck](https://aclanthology.org/2021.acl-long.4/) for functional tests and [Sap et al.](https://aclanthology.org/P19-1163/) for why dialect and annotation context require separate evaluation.
