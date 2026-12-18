# Benchmark for oslint and Stylelint

Real-world CLI benchmarks comparing [oslint](https://github.com/outslept/oslint)
and [Stylelint](https://stylelint.io), modeled after
[oxc-project/bench-linter](https://github.com/oxc-project/bench-linter).

Each benchmark uses the same Stylelint configuration and the same files for both
linters, so the measurement compares their linting engines rather than different
rule sets.

## Benchmarks

-   **[bench-bootstrap](./bench-bootstrap)** — Bootstrap SCSS (`standard-scss` rules)
-   **[bench-vant](./bench-vant)** — Vant Less (`standard-less` rules)
-   **[bench-animate](./bench-animate)** — Animate.css CSS (`standard` rules)

The source repositories are cloned at pinned tags into `tmp/` and are ignored by
git.

## Setup

Requirements:

-   Rust and Cargo (to build the release `oslint` binary)
-   Node.js and npm
-   Git
-   [hyperfine](https://github.com/sharkdp/hyperfine)

```sh
./init.sh
```

`init.sh` clones the benchmark projects, installs Stylelint and the standard
config packages, and builds `target/release/oslint` from this repository.

Set `OSLINT_BIN` to benchmark a different `oslint` binary. Relative paths are
resolved from `tasks/bench-linter`, for example:

```sh
OSLINT_BIN=../../target/debug/oslint ./bench-all.sh
```

## Run

Run all benchmarks:

```sh
./bench-all.sh
```

Run one benchmark:

```sh
cd bench-bootstrap && ./bench.sh
cd bench-vant && ./bench.sh
cd bench-animate && ./bench.sh
```

Extra arguments are passed to hyperfine, for example `./bench-all.sh --runs 5`
or `./bench-bootstrap/bench.sh --runs 3`.

Both commands are allowed to exit non-zero because the target repositories
contain existing Stylelint violations; hyperfine ignores the exit status with
`--ignore-failure`.
