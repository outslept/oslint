# Benchmarks

Criterion benchmarks for `oxstyle`, modeled after oxc's `tasks/benchmark`.

Inputs are real-world CSS / SCSS / Less / Sass files pinned by URL and cached
in `target/benchmark-inputs` on first run. They are downloaded once; later runs
work offline.

```sh
# Run everything
just benchmark

# Run one benchmark binary
just benchmark --bench linter
just benchmark --bench fix

# Save and compare baselines (critcmp: cargo binstall critcmp)
cargo bench -p oxstyle-benchmark --bench linter -- --save-baseline pr
git checkout main
cargo bench -p oxstyle-benchmark --bench linter -- --save-baseline main
critcmp main pr
```

Benches:

- `linter` - `oxstyle::lint_source` with the syntax-matching standard
  preset (`standard`, `standard-scss`, `standard-less`).
- `fix` - `lint_source` with `FixMode::Strict` and the same presets.

The parser is owned by `oxc-css-parser` and benchmarked there; oxstyle only
benchmarks its own linting and fixing pipeline.

## System benchmarking

`oxstyle-bench system` mirrors Stylelint's `scripts/benchmarking` runner. It
generates deterministic synthetic workspaces (`small`, `medium`, `large`,
`xlarge`) with realistic CSS/SCSS/Less files, rules, overrides, built-in
presets and reference files, then measures the library API and the `oxstyle`
CLI in fresh child processes. Timing statistics (trimmed mean, median, CV,
p95), peak working set and per-file cost are reported as text or JSON.

```sh
# Generate and benchmark all sizes, API and CLI modes.
just benchmark-system

# Only the small and medium workspaces, API mode.
just benchmark-system --sizes=small,medium --modes=api

# Faster local smoke run.
just benchmark-system --sizes=small --iterations=3 --warmup=1

# Save a baseline, then compare another run against it.
just benchmark-system --sizes=medium --save=baseline.json
just benchmark-system --sizes=medium --compare=baseline.json

# Compare two saved reports directly, or show a saved report.
cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- \
  system --compare=old.json --compare-to=new.json
cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- \
  system --show=results.json
```

JS plugins and custom syntax modules are unsupported (D2), so the generated
configs use only built-in rules and presets. The CLI mode resolves the
`oxstyle` binary next to `oxstyle-bench` (or `OXSTYLE_BIN`); `just benchmark-system`
builds the release binary first. Peak memory is queried from the OS on Windows
and sampled from `/proc` on Linux; other platforms report zero.

## Rule benchmarking

`oxstyle-bench rule <rule> <options>` benchmarks a single rule, like Stylelint's
`run-rule.mjs`: it duplicates the source five times, prints the warning count,
runs five warmup iterations and fifty measured iterations, and reports mean and
standard deviation. Options accept a bare string or JSON; `--source` is
repeatable and accepts local files or HTTP(S) URLs (cached under
`target/benchmark-inputs`).

```sh
just benchmark-rule value-keyword-case lower
just benchmark-rule 'selector-max-specificity' '["0,1,0"]' \
  --source=example/a.css --config='{"fix":true}'
```
