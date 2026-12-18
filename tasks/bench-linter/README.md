# Benchmark for oxstyle and Stylelint

Real-world CLI benchmarks comparing [oxstyle](https://github.com/outslept/oxstyle)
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

-   Rust and Cargo (to build the release `oxstyle` binary)
-   Node.js and npm
-   Git
-   [hyperfine](https://github.com/sharkdp/hyperfine)

On Windows, run the scripts from Git Bash or MSYS2 UCRT64 and make sure
`hyperfine` is on `PATH`.

```sh
./init.sh
```

`init.sh` clones the benchmark projects, installs Stylelint and the standard
config packages, and builds `target/release/oxstyle` from this repository.

Set `OXSTYLE_BIN` to benchmark a different `oxstyle` binary. Relative paths are
resolved from `tasks/bench-linter`, for example:

```sh
OXSTYLE_BIN=../../target/debug/oxstyle ./bench-all.sh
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

## Results

Single-machine results are committed from time to time; run `./bench-all.sh`
locally to reproduce them.

### Windows 10 Pro (UCRT64)

-   CPU: 11th Gen Intel Core i3-1115G4 (2 cores / 4 threads, 3.00 GHz)
-   RAM: 8 GB
-   OS: Windows 10 Pro (build 19045)
-   Node.js: 26.13.0
-   Stylelint: 18.2.0 (`stylelint-config-standard` 41.1.0,
    `stylelint-config-standard-scss` 18.0.0, `stylelint-config-standard-less`
    5.0.1)
-   oxstyle: release build from this repository

| Benchmark | oxstyle | Stylelint | Stylelint is |
| --- | --- | --- | --- |
| Bootstrap SCSS | 186.5 ms ± 8.8 ms | 1839.5 ms ± 85.4 ms | 9.9x slower |
| Vant Less | 62.6 ms ± 5.4 ms | 1104.4 ms ± 11.0 ms | 17.6x slower |
| Animate.css | 24.0 ms ± 1.8 ms | 750.7 ms ± 6.2 ms | 31.3x slower |

Raw hyperfine output:

Bootstrap SCSS:

```text
Benchmark 1: oxstyle (15 runs)
                mean     ±       σ          min     …     max
  Wall Time    186.5 ms  ±     8.8 ms     178.1 ms  …   211.9 ms

Benchmark 2: stylelint (10 runs)
                mean     ±       σ          min     …     max
  Wall Time   1839.5 ms  ±    85.4 ms    1770.7 ms  …  2053.1 ms          +886.3%  (9.9x slower)
```

Vant Less:

```text
Benchmark 1: oxstyle (45 runs)
                mean     ±       σ          min     …     max
  Wall Time     62.6 ms  ±     5.4 ms      55.5 ms  …    88.6 ms

Benchmark 2: stylelint (10 runs)
                mean     ±       σ          min     …     max
  Wall Time   1104.4 ms  ±    11.0 ms    1089.9 ms  …  1123.9 ms         +1664.4%  (17.6x slower)
```

Animate.css:

```text
Benchmark 1: oxstyle (130 runs)
                mean     ±       σ          min     …     max
  Wall Time     24.0 ms  ±     1.8 ms      21.8 ms  …    30.6 ms

Benchmark 2: stylelint (10 runs)
                mean     ±       σ          min     …     max
  Wall Time    750.7 ms  ±     6.2 ms     737.8 ms  …   758.7 ms         +3025.0%  (31.3x slower)
```
