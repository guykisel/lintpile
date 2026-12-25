# From a failure to a static check

Start with the earliest observable difference between a failure and a working case. Find the [stack and available inputs](tech-stack-coverage.md), then pick a **claim** and a **technique** below. They are independent: a forbidden dependency might be a single import, a manifest edge or a path through several modules. Each needs different evidence.

## What could go wrong?

| Check family | Ask | Example and counterexample |
| --- | --- | --- |
| Presence or prohibition | Is something required or disallowed here? | Debug call in shipping code versus a test helper |
| Shape, validity or range | Can the consumer read this value? | Offset outside the package versus a valid newer layout |
| Uniqueness or cardinality | How many entries are legal in this scope? | Repeated scalar INI key versus intentional array additions |
| Consistency or completeness | Do two representations agree? | Missing enum case versus an intentionally open registry |
| Identity or reference integrity | Does the intended target exist and resolve uniquely? | Missing Unity script versus a dependency omitted from a sparse checkout |
| Ordering or lifecycle | Must one event precede or follow another? | Resource leak on early return versus transfer to another owner |
| Reachability or isolation | Can one component depend on another, even indirectly? | Runtime path into editor code versus an editor-only branch |
| Information flow | Can specific data reach a sensitive destination? | Player ID sent to telemetry versus a constant event label |
| Compatibility or regression | Did this change break an unchanged consumer? | Renamed task attribute versus coordinated migration |
| Budget or convention | Is a measurable cost or pattern worth reviewing? | Repeated handwritten logic versus generated bindings |

## Which evidence distinguishes the cases?

**Built-in** means an example exists, not general support for the technique. **Probe** is research only. **Candidate** is a design option; **external** means consult another tool. Start with the smallest sufficient evidence, not necessarily a text search.

### Local checks

| Technique and example | Implementation | Advantage | Limit or test that changes the decision |
| --- | --- | --- | --- |
| Bytes and metadata · built-in `files/utf8-encoding` | Inspect bytes, paths or permissions through the supplied context | Works without parseable source | Classify binary inputs first; a byte change can alter data |
| Literal prefilter · built-in YAML triggers | Match any configured literal with Aho-Corasick before evaluating the rule | Avoids irrelevant rule work | Not a diagnostic. Other checks may still parse. Compare filtered and unfiltered results with annotations masked |
| Token or lexical state · candidate embedded placeholders | Track delimiters and escapes or use parser comment nodes | Separates comments from strings | Test raw strings and malformed input before trusting a hand-written scanner |
| Structural matching · built-in `smells/cpp-empty-catch` | Match concrete syntax tree nodes, constrain ancestors and exclude lookalikes in ast-grep YAML | Handles formatting and returns source spans | Similar syntax need not mean the same thing; try a nested callback |
| Binding and scope · built-in `smells/python-breakpoint` | Exclude selected local bindings using enclosing syntax | Reduces shadowing noise without a build | Conditional assignments can escape the approximation; compare with Python symbol tables |
| Literal interpretation · probe C++ sleep threshold | Parse units, suffixes and exponents; compare in a declared numeric domain | Recognizes equivalent spellings | Written decimal and runtime rounding differ at `0.016f`; leave variables unknown |
| Format grammar · built-in Unreal INI and BuildGraph | Parse sections, operators or XML elements before applying policy | Distinguishes valid repeats and nested constructs | Parsing one file cannot establish effective settings after overrides |
| Binary layout · built-in Unreal packages | Dispatch by version and bound offsets, lengths and counts before reading tables | Can inspect references without loading the engine | Test truncated and unsupported versions separately; a readable header does not prove a successful cook |

### Relationships, paths and changes

| Technique and example | Implementation | Advantage | Limit or test that changes the decision |
| --- | --- | --- | --- |
| Keyed join or schema comparison · probe C# task declarations versus XML | Index declarations by qualified identity and compare required fields at call sites | Explains both ends across languages | Missing assembly, stale schema or unresolved substitution makes absence uncertain |
| Graph traversal · built-in `arch/no-circular-dependencies` | Extract manifest edges, find strongly connected components, retain source locations | Finds multi-module cycles without enumerating all paths | Test unchanged neighbors and conditional edges; this check looks for components larger than one |
| Control flow and dominance · candidate missing guard | Build basic blocks and check whether every path to a use passes the right guard | Distinguishes guards from nearby unrelated tests | Include early exits, exceptions and invalidation; dominance alone does not prove the guard value |
| Typestate · candidate resource lifecycle | Track open, closed and transferred states across branches and exits | Explains the sequence leading to misuse | Aliases and implicit cleanup need modeling or an unknown result |
| Dataflow and taint · candidate telemetry | Propagate labels from selected fields through assignments to known sinks, modeling approved transformations | Finds indirect uses missed by name searches | Test unrelated same-name values, wrappers and transformations; keep examples synthetic |
| Abstract interpretation · candidate range check | Propagate intervals, join branches and widen loops until stable | Can rule out whole sets of invalid values | Loses correlations; distinguish possible from definite violations and model overflow |
| Call and effect analysis · probe synchronous load through a helper | Resolve callees and propagate effects only across synchronous edges | Gives a call chain rather than a lexical guess | Overloads, virtual dispatch and scheduling may require compiler evidence |
| Constraint solving · candidate conflicting target flags | Encode activation predicates and seek a satisfying target combination | Produces a concrete witness for interacting conditions | Validate against real target rules; timeout or missing constraints are not proof |
| Differential analysis · probe enum and codec | Compare resolved identities in two complete snapshots before filtering by changed paths | Exposes unchanged consumers | A line move or supported migration should stay quiet. Changed-file selection alone is not this analysis |

### Discovery and alternatives

| Technique and example | Implementation | Advantage | Limit or test that changes the decision |
| --- | --- | --- | --- |
| Metrics · built-in cognitive complexity | Count weighted control structures and nesting | Cheap review prioritization | Compare idioms per language; the score does not establish a defect |
| Similarity · built-in clone detection | Fingerprint filtered token sequences and compare shared regions | Finds non-adjacent repetition | Review generated code and intentional tables; filtering can hide clones |
| Convention mining · probe API pairs | Mine deduplicated history and test exceptions on later changes | Suggests local conventions | All four reviewed exceptions in the [name-only probe](research/static-analysis.md#convention-mining) were false alarms |
| Delegate · external .NET CA1854 | Compare the compiler-aware check with the C# dictionary hint on the same sites | Uses type evidence without building another frontend | Check actual availability, configuration and latency before removing standalone coverage |

For implementation details see [rule authoring](rule-authoring.md), [analysis probes](research/static-analysis.md), [telemetry research](telemetry-research.md) and [delegate or retire](rule-portfolio.md#when-to-delegate-or-retire). A reliable diagnostic still needs a separate [fix safety review](research/autofix-validation.md).

## Worked example: a hitch during Tick

A hitch is a runtime observation. Static analysis can identify a synchronous load expression, not its duration. Compare [the Unreal pattern](../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml) with the [helper probe](research/static-analysis.md#literal-thresholds-and-helper-calls) before proposing a new rule.

Windows release CLI at `2b78ba8a74914bdc764b19298fb889f075ef43d4`, temporary workspace with VCS and target detection disabled. Put each body in a separate `.cpp` file inside `void A::Tick(float dt){ ... }`. Run `lintpile check --no-cache --format agent` and inspect only `unreal/cpp-tick-synchronous-load`.

| Body | Observed with `[targets]` setting `unreal = "5.5"` | Interpretation |
| --- | --- | --- |
| `StaticLoadObject(x);` | One | Active positive control |
| `Queue([]{ StaticLoadObject(x); });` | None | A callback argument is not evidence of immediate execution |
| `[]{ StaticLoadObject(x); }();` | One | Immediately invoked lambda |
| `LoadLater();` with `void A::LoadLater(){ StaticLoadObject(x); }` after Tick | None | Helper calls are outside the direct pattern |

Without the target all four were quiet. Both runs exited 0. Neither the exit code nor a quiet callback alone verifies the rule. For a helper extension, require a resolved synchronous edge and a negative with an ambiguous overload. Keep the narrower rule if the distinction cannot be made.

## Record the decision

In the issue or review, capture: **failure and action → affected producers and consumers → existing coverage → smallest distinguishing fact → counterexample and unknown inputs → verification and corpus evidence → adopt, revise, delegate or drop**. Note what would reverse the decision. Use the [verification guide](rule-validation.md) and [corpus selection guide](benchmarking.md#finding-a-corpus). Update this registry when a new technique or a counterexample changes the choice, not for each new rule ID.
