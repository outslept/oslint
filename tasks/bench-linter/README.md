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
| Bootstrap SCSS | 151.7 ms ± 3.4 ms | 1662.0 ms ± 18.4 ms | 11.0x slower |
| Vant Less | 48.3 ms ± 1.2 ms | 1050.4 ms ± 14.7 ms | 21.7x slower |
| Animate.css | 16.3 ms ± 0.5 ms | 720.9 ms ± 7.3 ms | 44.2x slower |

Raw hyperfine output:

Bootstrap SCSS:

```text
Benchmark 1: oxstyle (19 runs)
                   mean ±     σ    min …   max
  Wall Time [ms]  151.7 ±   3.4  146.1 … 158.4

Benchmark 2: stylelint (10 runs)
                    mean ±     σ     min …    max
  Wall Time [ms]  1662.0 ±  18.4  1646.4 … 1703.6  +995.7%  (11.0x slower)
```

Vant Less:

```text
Benchmark 1: oxstyle (62 runs)
                   mean ±     σ    min …   max
  Wall Time [ms]   48.3 ±   1.2   46.5 …  52.2

Benchmark 2: stylelint (10 runs)
                    mean ±     σ     min …    max
  Wall Time [ms]  1050.4 ±  14.7  1035.0 … 1084.8  +2073.7%  (21.7x slower)
```

Animate.css:

```text
Benchmark 1: oxstyle (186 runs)
                   mean ±     σ    min …   max
  Wall Time [ms]   16.3 ±   0.5   15.5 …  18.8

Benchmark 2: stylelint (10 runs)
                    mean ±     σ     min …    max
  Wall Time [ms]  720.9 ±   7.3  706.8 … 730.4  +4323.9%  (44.2x slower)
```
