# Unreal INI assignment reader

This unpublished workspace crate reads one UTF-8 string without dependencies or filesystem access. Use it to compare ordered changes, including repeated keys that a settings map would discard.

```rust
use unreal_ini::{parse_unreal_ini, IniOp};

let text = "[Game]\n+K=A\n.K=A";
let parsed = parse_unreal_ini(text);
assert!(parsed.errors.is_empty());
assert_eq!(parsed.entries[0].op, IniOp::AddUnique);
assert_eq!(parsed.entries[1].op, IniOp::AddAlways);
assert_eq!(&text[parsed.entries[1].span.clone()], ".K=A");
```

Check `errors` before relying on a complete result. A malformed header leaves the current section active. `[]` ends it. `section_header` recognizes individual headers even in files with no assignments and returns the untrimmed name. The assignment reader trims section names, keys and values.

The reader handles physical LF or CRLF lines, an initial UTF-8 BOM, whole-line `;`, `#` and `//` comments and unquoted `//` after headers. Assignments require `=` even for `!`. Values remain opaque. This is not a lossless document model, a multiline or `UnrealBuildTool` parser, or an evaluator of merged settings. Comments and empty sections do not produce assignment records.

From the workspace root run `mise exec -- cargo test --locked -p unreal-ini`. To check the standalone package, run `mise exec -- cargo package --locked --offline -p unreal-ini`, unpack the `.crate` from `target/package` outside the checkout and use that directory as a Cargo path dependency. A consumer needs no Lintpile crates. Keep project detection, rule policy and conversion to Lintpile spans in `lintpile-unreal`.
