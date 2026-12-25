# Transferring a rule between stacks

Port the failure and the evidence, not the syntax. A sibling might already exist, require a narrower message, need compiler evidence or be better delegated. These comparisons are prompts, not a proposed rule per cell.

| Behavioral claim | Starting point and possible sibling | What must change | Distinguishing control or stop condition |
| --- | --- | --- | --- |
| Debugging left active | JS `debugger` to TS; compare Python `breakpoint()` | Statement node versus resolved callable | Object property named `debugger`; parameter named `breakpoint`. Transfer the statement check, not the binding assumptions |
| Debug output leaked | JS and TS `console.log` to Rust `dbg!` | Resolve shadowing; Rust macro returns the value | Logger injected by caller, intentional CLI output, value used in expression. No generic deletion |
| Assertion compares a value to itself | Python, Rust, C++, C# and TS | Check equality semantics, repeated evaluation and positive versus negative assertions | `next()` twice, NaN, overloaded equality. [Review stable operands](https://github.com/guykisel/lintpile/issues/194) before broadening |
| Two lookups for one key | C# `ContainsKey` to Python membership | Separate reads from writes, missing from present-null, and custom mapping behavior | Assignment to the guarded key; compare .NET CA1854 where available |
| Exception silently ignored | Empty C++/C#/JS/TS catch to Python `except: pass` | Match grammar-specific empty bodies and decide whether an explanatory comment matters | Rethrow, expected cancellation and cleanup. A comment does not prove handling |
| Placeholder shipped | Rust `todo!` to Lua `error` or C# exception | Distinguish a known construct from message text | Localized prose or an exercise starter. Test a real placeholder and a word containing the marker |
| Runtime module depends on tooling | Cargo to Unity assemblies to Unreal modules | Resolve Cargo aliases, Unity GUIDs or conditional C# declarations before reusing graph logic | Same labels with different resolved identity. Withhold the missing-edge claim if the graph is incomplete |
| Broken content reference | Unity `.meta` to Godot UID to Unreal package | Use the owning engine's identity, fallback and redirect rules | Asset move preserving identity versus deletion. Never infer identity solely from a filename |

## Transfer probe: debugger and logger rules

**Decision:** reuse a structural match for a debugger statement, but do not claim it resolves a callable. A shadowed name that still fires would disprove that stronger claim. These are small controls, not a population estimate.

Windows, 2026-12-24, `2b78ba8a74914bdc764b19298fb889f075ef43d4` plus documentation edits, debug CLI. In a temporary directory set `vcs = "none"` and `detect_targets = false` under `[workspace]` in `lintpile.toml`. Use separate UTF-8 files with final LF. Each `\n` below is a newline. Run `lintpile check --no-cache --format agent`. Inspect rule IDs and lines, not the policy exit (0). No fixes on these findings. No sample code execution is required.

### JavaScript and TypeScript

Run each fragment as both `.js` and `.ts`. Both languages produced the same decisions for their respective `smells/js-*` and `smells/ts-*` rules.

| Fragment | Observed | Expected distinction |
| --- | --- | --- |
| `if (foo) debugger` | Debugger at column 10, bytes `[9,17)` | Statement; no automatic removal |
| `var test = { debugger: 1 }; test.debugger;` | Quiet | Property, not a statement |
| `console.log(1);` | Log finding | Positive under the global logger assumption |
| `const console = logger; console.log(1);` | Quiet | Local binding |
| `function f(console){ console.log(1); }` | Quiet | Parameter binding |
| `function f({console}){ console.log(1); }` | Log finding | Destructuring binds a parameter too. The finding cannot establish a global receiver |

The first pair follows [ESLint's tests](https://github.com/eslint/eslint/blob/a317552d1ecd184c5ec85c3feccf66235ac58cc9/tests/lib/rules/no-debugger.js#L19-L38). Its [statement visitor](https://github.com/eslint/eslint/blob/a317552d1ecd184c5ec85c3feccf66235ac58cc9/lib/rules/no-debugger.js#L33) needs no binding lookup. By contrast [no-console](https://github.com/eslint/eslint/blob/a317552d1ecd184c5ec85c3feccf66235ac58cc9/lib/rules/no-console.js#L204-L223) examines references in scope and [tests a local binding](https://github.com/eslint/eslint/blob/a317552d1ecd184c5ec85c3feccf66235ac58cc9/tests/lib/rules/no-console.js#L41). Source review only, not an ESLint run. An independent Node 26.15.1 control called the last function with `{console:{log:x=>events.push(x)}}` and an initially empty `events` array. It captured `[1]` in the injected logger. This verifies the JS receiver, not whether the log is useful.

### Python

Compare `smells/python-breakpoint` with `ruff check --no-cache --isolated --select T100 --output-format json .` using locked Ruff 0.17.8 (exit 1). Numbers are **lines reported**. Neither checker changed input bytes.

| Fragment | Lintpile | Ruff | Interpretation |
| --- | --- | --- | --- |
| `breakpoint()` | 1 | 1 | Direct control |
| `def f(breakpoint):\n    breakpoint()` | None | None | Local parameter |
| `breakpoint = print\nbreakpoint()` | 2 | None | Module rebinding, not the builtin |
| `def f(flag):\n    if flag: breakpoint = print\n    breakpoint()` | 3 | None | Local even if unbound on one path |
| `import builtins\nbuiltins.breakpoint()` | None | 2 | Qualified builtin outside direct pattern |
| `from builtins import breakpoint as stop\nstop()` | None | 1, 2 | Import and call, not two call sites |
| `obj.breakpoint()` | None | None | Unresolved receiver; spelling alone is insufficient |

Python 3.12.9 `symtable` classified the conditional binding as local, consistent with the [language reference](https://docs.python.org/3.12/reference/executionmodel.html#resolution-of-names). The unassigned path can raise `UnboundLocalError`; that is a different defect. Ruff [distinguishes debugger calls and imports](https://github.com/astral-sh/ruff/blob/9c57bfb5156c57d704518ceee4fbbc39545a5ace/crates/ruff_linter/src/rules/flake8_debugger/rules/debugger.rs#L53-L125). Do not compare raw counts as though their units matched.

**Next test:** for [binding research](https://github.com/guykisel/lintpile/issues/76), compare a narrow guard with a scope-aware analyzer on held-out declarations, destructuring aliases and nested functions. Preserve the direct control and a global use outside the local scope. Prefer the existing semantic tool where available if a syntax change trades these false alarms for missed global calls. Do not change defaults on these samples alone.
