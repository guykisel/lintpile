# Lintpile quick start

Compare the archive's SHA-256 digest with the release checksums. Extract the archive and put the executable on your PATH. On Linux and macOS, keep its executable permission. The binary includes the default rules and parsers.

From the repository you want to check, run

```sh
lintpile context
lintpile check
lintpile rules --format json
lintpile fix --dry-run
```

Check exits with 0 when policy permits, 1 for blocking findings and 2 for execution errors. Review proposed edits before running `lintpile fix`. Use version control to review the resulting diff.

For project settings, copy `lintpile.example.toml` to `lintpile.toml` in the project root and place `lintpile.config.schema.json` beside it. Add your own YAML files under `rules/` or pass `--rule-dir` or `--rule` to a check.

See the [project guides](https://github.com/guykisel/lintpile#readme) for details. Lintpile is available under MIT or Apache-2.0 at your option. See the included license texts and third-party notices.
