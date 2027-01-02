# FASTBuild and GameMaker preflight

Except for the GameMaker checks below, these are proposed checks. The research covered documentation and project descriptions. Neither toolchain was run. Use target-specific fixtures before enabling blocking rules.

## FASTBuild

Treat BFF as a language. The [syntax guide](https://fastbuild.org/docs/syntaxguide.html) describes includes, imports, variables and conditional evaluation. Preserve the use site and definition chain for expanded paths. Use a pinned platform, environment and configuration. A file on disk can contain mutually exclusive targets.

| Check | Example | Evidence needed |
|---|---|---|
| Input coverage | An asset generator reads a settings file mentioned in its arguments, yet editing the settings leaves generated content stale | Compare a declared tool contract with [Exec inputs](https://fastbuild.org/docs/functions/exec.html), directory patterns and exclusions. An argument can be a destination. Warn on uncertain reads |
| Output conflicts | Two active generators write the same output after variable expansion | Normalize relative to each working directory and target filesystem. Test distinct Debug and Release roots and exclusive branches |
| Remote tool completeness | The compiler succeeds locally but a worker lacks a required companion library | Compare known tool requirements with the [Compiler distribution settings](https://fastbuild.org/docs/functions/compiler.html), including ExtraFiles and the worker image |
| Target drift | BuildGraph or a CI wrapper requests an alias missing from the selected BFF configuration | Resolve wrapper arguments, includes and aliases. Hidden targets may be absent from the public listing |
| Compile impact | A shared settings edit expands the set of affected translation units | Compare evaluated graphs and compilation databases. Verify predictions against actual rebuilds before making skip decisions |

The [FASTBuild command reference](https://fastbuild.org/docs/options.html) makes an artifact adapter a practical first step. Import `-dotfull` for known file dependencies because ordinary DOT output prunes leaf files. Compare representative paths with `-showdeps`, use `-compdb` for compilation commands and correlate with a JSON build report. Record tool version, target, revision and whether dependency discovery ran. A cold graph can be incomplete. Test one input edit, one unrelated edit and one missing output against clean and incremental builds. Reuse the same analysis for private build DSLs through [shared CI contracts](ci-toolchains.md).

## GameMaker

The default `gamemaker` feature and standalone `lintpile-gamemaker` pack check `.yyp` files with `resourceType: GMProject` and `resourceVersion: "2.0"`. Two preview warnings use only the project manifest, so a sparse checkout is sufficient:

- `gamemaker/resource-collision` reports each registration after the first with the same `resources[].id.path`, ignoring ASCII case. Resolve duplicates or rename resources that would collide on a case-insensitive export.
- `gamemaker/room-order` reports a `RoomOrderNodes[].roomId` whose name and path do not match **one** resource exactly. After a rename or merge, restore the registration or correct the order entry. Rooms need not appear in the order list.

Two workspace checks compare each registration with observed version `2.0` `.yy` files relative to the directory containing the `.yyp`:

- `gamemaker/resource-name` reports an exact path whose descriptor declares a different `name`.
- `gamemaker/resource-path-case` reports a path differing only in ASCII case when the exact path is unseen, one spelling is observed and the descriptor name agrees. For example, a manifest may still say `objects/Ship/Ship.yy` after the directory became `ship`.

The finding links both files, so selecting either one can surface it. The checks use the selected snapshot, including staged contents for `--staged`. An absent descriptor, multiple case alternatives or an unrelated file with the same basename do not establish a mismatch. Neither rule proves that a checkout is complete.

Three more preview warnings inspect individual `GMObject` `.yy` descriptors (resource version `2.0`):

- `gamemaker/duplicate-event` checks repeated Create, Step, Draw and Collision slots. Different event numbers or different collision targets are distinct. Inherited events are not compared.
- `gamemaker/collision-target` checks for absent, null or empty collision targets on Collision events. It does not require the target file on disk.
- `gamemaker/self-parent` reports a parent reference matching the object's own name and descriptor path. It does not detect longer inheritance cycles.

When upgrading from the initial preview, change `files/gamemaker-resource-collision` to `gamemaker/resource-collision` and `files/gamemaker-room-order` to `gamemaker/room-order` in rule settings and suppressions. Review baseline changes. Disabling generic file hygiene no longer disables these checks.

`gamemaker/invalid-descriptor` reports a parser error at its original source location instead of checking a partial descriptor. The reader accepts comments, a UTF-8 BOM and trailing commas, but not unquoted keys, single quotes or missing commas. This is a reader policy, not a claim about IDE support. `.yy` also names unrelated grammars, so look for JSON-like input with a `"resourceType"` or `"$GM` marker. Other resource kinds and versions do not receive object or project schema checks.

`gamemaker/event-sidecar` checks the other direction: given an observed script in `objects/Ship/`, does `objects/Ship/Ship.yy` declare a matching local event? It recognizes `Create_0.gml`, `Step_N.gml` and `Draw_N.gml` (canonical nonnegative decimal numbers), and `Collision_Target.gml` (ASCII identifier). Match the collision **name**, not its event number. For example, two collisions numbered zero can own different files. The warning links the script to the object. Preserve the script and review both sides of a rename before editing.

The check requires a matching object name and an explicit `eventList` in version `2.0` data. An empty list is evidence; an omitted list is not. It never requires a child to copy inherited scripts, reads no GML code and cannot establish that a file is unused. It skips ambiguous targets: [GMEdit’s reader](https://github.com/YellowAfterlife/GMEdit/blob/6adfa6dfe234c41e89698ea7578852daeb73caff/src/yy/YyObjectEvent.hx#L42-L49) can interpret a null collision target as self. Its [filename mapping](https://github.com/YellowAfterlife/GMEdit/blob/6adfa6dfe234c41e89698ea7578852daeb73caff/src/yy/YyEvent.hx#L10-L17) and the Breakout sample are evidence for this convention, not compiler validation.

Semantic messages use zero-based array indices. The checks do not verify room types or run GML.

### Proposed extensions

Extend descriptor matches to sprite frames. Require a complete inventory before diagnosing missing resources on a clean export. Check for missing event scripts only with version and compiler evidence. Include inherited events, optional files, dynamic asset references and generated resources as counterexamples. Unreferenced does not mean safe to delete.

| Existing work | What to evaluate |
|---|---|
| [Feather](https://manual.gamemaker.io/monthly/en/Setting_Up_And_Version_Information/IDE_Preferences/Feather_Settings.htm) | Compare IDE diagnostics under the team's selected type settings with CLI results |
| [gmcheck](https://github.com/Yuliosity/gmcheck) | The README describes GML 2.3 features, resource and type checks and HTML output. It lists unsupported regions and possible false positives. Verify current syntax, diagnostic locations and output stability before integrating |
| [Stitch](https://github.com/bscotch/stitch) | First candidate for a CI comparison. It documents a GML checker, semantic analysis, project tooling and YY validation. Verify machine output, installed runtime compatibility and distribution requirements independently |
| [Project format history](https://github.com/bscotch/gamemaker-info/blob/develop/notes/gamemaker-projects.md) | Pin fixtures by IDE and project format. An unfamiliar version should produce an explicit coverage gap |

For a pilot, remove a referenced sprite frame, rename a script with a case-only change, introduce a known bad resource reference and leave one valid dynamic lookup intact. Compare results across editor, analyzer and clean build. Preserve the original tool and rule ID. Collapse duplicate findings only with matching evidence. Prefer importing versioned reports over executing project scripts. Apply the [same adoption workflow](ratcheting.md) after diagnostic identity is stable.

### GML parser comparison: is this a direct call?

Start with one observable fact, not a warning about missing inheritance. Can an adapter return the original byte range of each direct `event_inherited()` callee in an event script? Count an unqualified identifier with zero arguments, not a member call, string, comment or macro definition. Do not expand macros or infer runtime dispatch. A script can intentionally override a parent without calling it.

Use these independent inputs as a small acceptance test. Decode each JSON string once and encode as UTF-8 without adding a newline. The second field lists zero-based, end-exclusive identifier ranges in source order. `[]` means a complete scan with no matching call. `null` requires an incomplete result, even if a parser recovers a tree. These are expected results, not measurements of the tools below.

```json
[
  ["event_inherited();", [[0, 15]]],
  ["event_inherited(); event_inherited();", [[0, 15], [19, 34]]],
  ["/*é*/\r\nevent_inherited /*x*/ ();", [[8, 23]]],
  ["/*🚀*/event_inherited();", [[8, 23]]],
  ["var s = \"event_inherited()\"; event_inherited();", [[29, 44]]],
  ["// event_inherited();", []],
  ["/* event_inherited(); */", []],
  ["other.event_inherited();", []],
  ["#macro BASE event_inherited()\n", []],
  ["#macro BASE \\\r\n    event_inherited()\r\n", []],
  ["var x = ; event_inherited();", null],
  ["/* event_inherited();", null],
  ["event_inherited(); /*", null]
]
```

A byte search for `event_inherited(` disagrees on seven of the ten complete inputs: it misses the call with the intervening comment, selects the quoted occurrence and counts five lookalikes. It also cannot establish completeness. The rocket example starts the identifier at byte 8 but at JavaScript string index 6. Require the reported range to select exactly `event_inherited` in the **original** bytes. Matching the text alone would still accept the wrong occurrence on the line with the string.

#### Which adapter to try first

Source review only. No external parser, IDE or compiler was run. The [PyPI `tree-sitter-gml` 0.1.1 package](https://pypi.org/project/tree-sitter-gml/0.1.1/) targets **Game Modeling Language**, not GameMaker.

- **Native Rust:** try [gml-lint’s parser](https://github.com/codename-B/gml-lint/blob/df20e587026a1156e3fac0d8477b1d18af7eb080/crates/gml_linter/src/parser/parse.rs#L34-L74) first in an isolated comparison. It borrows source, returns errors instead of a partial program and distinguishes [calls from member access](https://github.com/codename-B/gml-lint/blob/df20e587026a1156e3fac0d8477b1d18af7eb080/crates/gml_linter/src/parser/parse.rs#L1191-L1206). Use the identifier’s [byte span](https://github.com/codename-B/gml-lint/blob/df20e587026a1156e3fac0d8477b1d18af7eb080/crates/gml_linter/src/lexer/token.rs#L3-L8), not the whole call. Check that [unterminated comment errors](https://github.com/codename-B/gml-lint/blob/df20e587026a1156e3fac0d8477b1d18af7eb080/crates/gml_linter/src/lexer/lex.rs#L495-L507) reach the caller and that [continued macro bodies](https://github.com/codename-B/gml-lint/blob/df20e587026a1156e3fac0d8477b1d18af7eb080/crates/gml_linter/src/lexer/lex.rs#L946-L974) stay out of the call list.
- **Duck:** [the parser](https://github.com/imlazyeye/duck/blob/86db8a1dd1ad499b50f7f6b1ad086a0f64b044af/src/parse/parser.rs#L23-L55) requires static source. Do not leak a buffer per file to satisfy that lifetime. The lexer [returns EOF inside an unclosed comment](https://github.com/imlazyeye/duck/blob/86db8a1dd1ad499b50f7f6b1ad086a0f64b044af/src/parse/lexer.rs#L298-L311) and [ends iteration at EOF](https://github.com/imlazyeye/duck/blob/86db8a1dd1ad499b50f7f6b1ad086a0f64b044af/src/parse/lexer.rs#L543-L551). An AST alone is insufficient evidence of a complete read. Reconsider if an adapter demonstrates bounded ownership and distinguishes both malformed comment cases.
- **Independent comparison:** Stitch’s [GML syntax package](https://github.com/bscotch/stitch/blob/dbe05b5d44df21b7adf1cf3de02bcbf3dcd8b5dd/packages/gml-syntax/src/parser.ts#L92-L99) returns a tree alongside lexer and parser diagnostics. Check both and convert [JavaScript string positions](https://github.com/bscotch/stitch/blob/dbe05b5d44df21b7adf1cf3de02bcbf3dcd8b5dd/packages/gml-syntax/src/lexer.ts#L126-L135) before comparing.
- **Diagnostic comparison:** In gmcheck, [call expressions](https://github.com/Yuliosity/gmcheck/blob/71b18ec697a8fa433baa2c0ea50b803efc45b9ea/src/Language/GML/Parser/AST.hs#L162-L174) have [line and column starts](https://github.com/Yuliosity/gmcheck/blob/71b18ec697a8fa433baa2c0ea50b803efc45b9ea/src/Language/GML/Parser/Lexer.hs#L122-L124), not a ready-made byte range. Verify column semantics before translating. Compare Feather and gmcheck diagnostics separately: silence from a linter is not a negative call inventory.

Before adopting a dependency, record the exact tool and configuration, compare every range and incomplete result, then repeat on manually annotated scripts from the pinned GameMaker sample. Reject an adapter that silently drops a file or turns a parse failure into an empty list. Passing this probe does not establish general GML support.
