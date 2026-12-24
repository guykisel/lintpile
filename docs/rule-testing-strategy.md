# Testing and choosing a rule implementation

Use the simplest implementation that can express the evidence needed for a correct decision. A test should show where a rule applies, how it can be wrong and what the developer should do about it.

## Three experiments on existing rules

Reproduce from the project root with Python 3.10 or later. The [experiment](../experiments/rule_quality.py) runs the debug CLI on a temporary copy of the rules with embedded rules disabled, VCS disabled and Unreal 5.5 selected. It makes no changes to project rules. The probes are specific to the current rule definitions. Update the probes when those definitions change.

```sh
mise run test-rule-quality
```

The tables record the original Windows experiment on the cd985d9 worktree with 62 assertions. The first expansion reached 70 assertions. The [rule audit](rule-audit.md) prompted nine more across the same ten fixtures. CI runs the probes on Windows and Linux. These selected examples cannot estimate overall rule accuracy or release speed.

### Can the fixtures tell a broken matcher from the original?

Each mutation changed one requirement. An independent control file produced zero hits before and exactly one on line one after the change. This establishes a real behavior change. I then ran the existing suite and repeated it with the control marked as a negative fixture. All four added controls passed against the original rules.

| Change to a disposable rule | Distinguishing example | Existing tests | With extra case |
|---|---|---|---|
| Python membership guard and lookup may use different keys | `if key in data: use(data[other])` | Survived | Caught |
| C# ContainsKey guard and indexer may use different keys | `if (d.ContainsKey(k)) { Use(d[j]); }` | Survived | Caught |
| Python equality assertion may use different operands | `assert a == b` | Caught | Caught |
| TypeScript logging may use any receiver | `logger.log(value)` | Survived | Caught |

Inspect survivors individually. An equivalent mutant, a rule that failed to load and a real missed behavioral difference need different treatment. For native code use [cargo-mutants outcomes](https://mutants.rs/using-results.html) as a guide. Avoid a global mutation percentage as a promotion gate.

The permanent fixtures now catch all four mutations. Each probe first verifies that the original accepts the control and the mutant reports it exactly once. It then requires a fixture failure naming that rule. A loading error or a failure for an unrelated rule cannot satisfy the probe.

### Does the rule belong in YAML or Rust?

The original [Unreal path check](../crates/vetkit-unreal/src/cpp.rs) searched a line for a loader name and a literal. The experimental YAML matcher binds the second argument of one LoadObject template call to a TEXT string literal. Expected behavior was specified by the argument passed to the loader.

| Input | Expected | Native line check | YAML probe |
|---|---|---|---|
| Direct /Game/ argument | Hit | Hit | Hit |
| Same call split before TEXT | Hit | Miss | Hit |
| /Engine/ argument followed by a separate log of a /Game/ path on the same line | Quiet | Hit | Quiet |
| Direct /Engine/ argument | Quiet | Quiet | Quiet |

Both implementations now agree with all four expectations. Keep the YAML comparison in the test project. The native rule retains Unreal activation and standalone support. It parses candidate C++ files with tree-sitter and checks the second argument of `LoadObject` and `FindObject`, the third of `StaticLoadObject` and the first of `ConstructorHelpers` object and class finders. Generated layouts vary comments, whitespace and line endings. The test checks the exact span and keeps an unrelated path nearby.

The rule recognizes direct literals and `TEXT` wrappers. It cannot resolve overloads, aliases, computed paths or arbitrary macros. It asks for cook coverage review. Only the actual package manifest can establish inclusion. The ID is unchanged. Review baseline differences because spans now cover individual calls or initializers and a line may yield multiple findings.

In the other direction, a YAML rule that matches a loader inside Tick can answer a lexical question. To claim that a load executes every frame through a wrapper, model the call and execution context in a native analysis or consume a trusted engine fact. A scheduled lambda is a useful counterexample. Keep the YAML rule narrow if the richer answer is unnecessary.

### Is the rule doing avoidable work?

The probe traces twenty synthetic Rust files. Nineteen have neither macro. One contains a comment between dbg and its exclamation mark and also uses todo. The shipped triggers use the identifier names alone. The probe removes them in the reference copy and compares the full agent findings. Both rules produce one finding each.

| YAML rule targeting Rust | Matcher invocations before | After |
|---|---:|---:|
| smells/rust-dbg-macro | 20 | 1 |
| smells/rust-todo-macro | 20 | 1 |

The trace counts calls to the [per-rule evaluator](../crates/vetkit-yaml/src/lib.rs). Measure elapsed time separately.

### Local release comparison

Run in PowerShell from the project root.

```powershell
mise exec -- cargo build --release --locked -p vetkit-cli
$env:RAYON_NUM_THREADS = "4"
mise exec -- python experiments/rule_quality.py --release-comparison
```

Windows 11, Ryzen 7 7840U, rustc 1.100.1, cd985d9 with working changes. The probe copied all 35 Rust files under crates (SHA-256 of paths and bytes `1dd8f007b815e21c3ba47096367d151563cb349444dbc45a458155ecacfc160e`) and added one file containing both macros. The source alone produced zero findings. All runs with the extra file returned the same two findings.

| Uncached release scan | Median | p95 |
|---|---:|---:|
| Both triggers removed | 90.04 ms | 95.80 ms |
| Both triggers enabled | 79.50 ms | 83.65 ms |

Each variant had one warmup and 20 measured runs in alternating order. Times include process startup, uncached scanning and decoding the agent report. This small comparison supports keeping the triggers. It leaves memory use, cached changes, high match density and large repositories unmeasured. Follow the [release benchmark protocol](benchmarking.md) for those claims.

## Other techniques worth adopting

| Technique | Vetkit example | Evidence to require |
|---|---|---|
| Metamorphic testing | Reformat a single-line load across lines, change line endings or rename an unrelated parameter | Preserve the intended outcome and anchoring on the transformed code. Recompute positions. Only vary semantics-preserving features for that language |
| Differential testing | Compare Rust and YAML, cached and uncached, or a matcher with and without its prefilter | Investigate disagreements against independently labeled inputs. Agreement alone can hide a shared bug |
| Property-based generation and shrinking | Generate dictionary guards with same and different keys, then shrink a failing case | Preserve the smallest counterexample as a regression. Keep a working positive alongside each negative |
| Combinatorial testing | Cross engine version, file extension, macro alias, configuration and scope | Cover pairs cheaply, then explicitly cover known higher-order dependencies such as platform, target and editor feature |
| Boundary and decision testing | Exercise below, at and above a path limit. Toggle one gate at a time while the others permit a match | Show that each condition can independently change an outcome |
| Historical bug replay | Run against the last broken asset graph and the first fixed revision with the same target | Flag the known failure before the cook and stay quiet after repair. Include unrelated edits as controls |
| Stateful testing | Add, rename, delete, restore and reconfigure a referenced asset through multiple cached runs | Compare each transition to clean analysis of the same snapshot |
| Coverage-guided fuzzing | Truncate a binary header, vary lengths and nest malformed DSL constructs | Bound time, allocation and reads. Preserve an explicit incomplete outcome when required input cannot be decoded |
| Behavioral fix testing | Execute reviewed, inert examples before and after a rewrite, including side effects and exception paths | Check observable behavior as well as golden bytes, parsing and idempotence. Never execute arbitrary repository code during ordinary lint |

Method references include [compiler validation using equivalent variants](https://www.vuminhle.com/pdf/pldi14-emi.pdf), [NIST combinatorial testing guidance](https://csrc.nist.gov/Projects/automated-combinatorial-testing-for-software/faqs) and [LLVM coverage-guided fuzzing](https://www.llvm.org/docs/LibFuzzer.html). These motivate the techniques. Vetkit results above are local observations.

## When a rule is difficult to test

Ask whether one small fixture can trigger it, whether changing one fact can silence it and whether an independent reviewer can specify the expected result. If every test needs an editor, depot or full build, separate fact extraction from policy. Test the decision on tiny synthetic facts. Test the exporter against versioned samples. Keep a small live integration suite to catch drift. If a rule needs information that the available inputs cannot supply, narrow its claim, make it advisory or defer it.

Run cheap paired cases on every rule change. Run targeted mutations and comparisons when a family or parser changes. Schedule large historical replays, sustained fuzzing and scale tests separately. Treat difficulty, complexity and raw timings as review signals. A reproduced incorrect result is a concrete regression.
