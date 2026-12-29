# Retained Rust experiments

Run `mise run rust-experiments` from the repository root. This checks formatting,
[dependency policy](../../deny.toml), Clippy and tests with a separate lockfile
and `target/experiments`. To repeat one comparison after fetching dependencies:

```sh
mise exec -- cargo test --locked --offline --manifest-path experiments/rust/Cargo.toml --target-dir target/experiments -p curve-extrema
```

The [experiment workflow](../../.github/workflows/rust-experiments.yml) checks
changes here on Windows and Ubuntu. These tests are not in the production
workspace or `mise run verify`. The repository self-check excludes only the
experiment manifests from its input, so the extra packages cannot dilute the
production coupling metric. It still checks the Rust sources.

## What the controls establish

- [Floating-point decisions](float-decisions/tests/reference.rs) · [#636](https://github.com/guykisel/lintpile/issues/636).
  Does rounding the product before adding change the sign test? For
  `(1+e)(1-e)-1` the exact residual is `-e²`. With nearest-even rounding,
  `rustc_apfloat` gives negative versus zero at `e = 2^-13` (binary32) and
  `2^-27` (binary64). Doubling each input epsilon gives agreement on negative.
  Retain as a bit-level reference, not evidence of which instructions a build ran.
- [Curve extrema](curve-extrema/tests/reference.rs) · [#810](https://github.com/guykisel/lintpile/issues/810).
  Can Kurbo find violations between 17 evenly spaced samples? Compare 84 scalar
  cubics with analytic extrema, including time reversal and value reflection.
  At tolerance `1e-12`, extrema find all 40 violations; the grid misses all 40.
  Both keep 40 inside cases and four tangent contacts quiet. At `k = 2.2494`
  a root at the endpoint can round to `0.9999999999999997`. Check the witness
  and evaluate all candidates rather than counting roots. This is not a certified
  bound for arbitrary curves or an engine interpolation model.

## Adding a comparison

Keep one-off probes disposable. Retain a test when another run could change a
[research decision](../../docs/research-workflow.md). Add a non-publishable
member here with a known answer, a near miss and a documented limitation.
Use `[dependencies]` for the candidate in these test-only packages: with
cargo-deny 0.22.3 the dev-only variant listed only the two local packages.
Check `mise exec -- cargo deny --manifest-path experiments/rust/Cargo.toml list`
against the active Cargo tree. Review the [supply chain](../../docs/quality-standards.md#supply-chain-review)
before executing new code. Commit the nested lockfile, not build output.
Experiments may depend on production crates, never the reverse. A separate
workspace isolates dependency resolution, not execution privileges.
