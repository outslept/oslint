# Benchmarks

Criterion benchmarks for `oslint`, modeled after oxc's `tasks/benchmark`.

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
cargo bench -p oslint-benchmark --bench linter -- --save-baseline pr
git checkout main
cargo bench -p oslint-benchmark --bench linter -- --save-baseline main
critcmp main pr
```

Benches:

- `linter` - `oslint::project::lint_source` with the syntax-matching standard
  preset (`standard`, `standard-scss`, `standard-less`).
- `fix` - `lint_source` with `FixMode::Strict` and the same presets.

The parser is owned by `oxc-css-parser` and benchmarked there; oslint only
benchmarks its own linting and fixing pipeline.
