# oxstyle task runner.
#
# Every recipe here mirrors .github/workflows/ci.yml. If you change one,
# change the other — the point of this file is that `just check` and CI
# mean the same thing.

set shell := ["bash", "-euo", "pipefail", "-c"]
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

default:
    @just --list

# --- Rust: format, lint, test ------------------------------------------------

# Rewrite formatting across the whole workspace.
fmt:
    cargo fmt --all

# Match CI: check formatting across the whole Rust workspace.
fmt-check:
    cargo fmt --all --check

# Non-strict diagnostics; the full quality gate uses `clippy-strict`.
clippy:
    cargo clippy --locked --workspace --all-targets --all-features

clippy-strict:
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings

test:
    cargo test --locked --workspace --all-targets --all-features

# Install hygiene tools used by CI (one-time local setup; needs Cargo and Go).
hygiene-install:
    cargo install --locked cargo-shear typos-cli
    cargo install --locked cargo-deny --version 0.22.3
    cargo install --locked zizmor --version 1.33.1
    go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12

# Check for unused Rust dependencies.
shear:
    cargo shear --locked --deny-warnings

# Check spelling while preserving intentional malformed CSS fixtures.
typos:
    typos --config .typos.toml

# Lint GitHub Actions workflows.
workflows:
    actionlint
    zizmor --pedantic --strict-collection --show-audit-urls=always --format=github .github/workflows

# Run Stylelint conformance suite and update snapshots (or filter: `just conformance color -v`).
conformance *args:
    cargo run --locked --release -p oxstyle-conformance -- {{args}}

# Verify Stylelint conformance snapshots match disk and zero panics occur.
conformance-check:
    cargo run --locked --release -p oxstyle-conformance -- --check

# Run benchmarks (or filter: `just benchmark --bench linter`).
benchmark *args:
    cargo bench --locked -p oxstyle-benchmark {{args}}

# Run system benchmarks over synthetic workspaces (API and CLI modes).
benchmark-system *args:
    cargo build --locked --release --bin oxstyle
    cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- system {{args}}

# Run a single-rule benchmark: `just benchmark-rule value-keyword-case lower`.
benchmark-rule *args:
    cargo run --locked --release -p oxstyle-benchmark --bin oxstyle-bench -- rule {{args}}

# The full CI quality gate, runnable locally.
check: check-versions fmt-check clippy-strict test conformance-check shear typos deny workflows

# Run the Stylelint-compatible system tests (needs a built Node-API binary).
system-tests *args:
    node --test {{args}} "system-tests/**/*.test.*js"

# --- Build and run -----------------------------------------------------------

build:
    cargo build --locked --release --bin oxstyle

# just run "src/**/*.css" --fix
run *args:
    cargo run --locked --quiet --bin oxstyle -- {{args}}

# --- Node-API package --------------------------------------------------------

[working-directory: 'napi']
napi-install:
    npm ci --ignore-scripts --no-audit --no-fund

[working-directory: 'napi']
napi-build:
    npm run build

[working-directory: 'napi']
napi-test:
    npm test
    npm run test:types
    npm run test:schema

# Node-API tests never build without the .node binary, so chain the install.
napi: napi-install napi-build napi-test

# The example project uses pnpm.
example:
    pnpm --dir example install
    pnpm --dir example run lint

# Run the local playground dev server.
playground:
    pnpm --dir playground dev

# --- Release hygiene ---------------------------------------------------------

# The same check the CI `rust` job runs before anything else (cross-platform via Node).
check-versions:
    node -e "const fs = require('fs'); const npmVer = JSON.parse(fs.readFileSync('napi/package.json', 'utf8')).version; const cargoVer = fs.readFileSync('Cargo.toml', 'utf8').match(/^version\s*=\s*\x22([^\x22]+)\x22/m)[1]; if (npmVer !== cargoVer) { console.error('npm version ' + npmVer + ' does not match Cargo version ' + cargoVer); process.exit(1); } console.log('versions agree: ' + npmVer);"

# Advisory, license, ban and source checks. Needs `cargo install cargo-deny`.
deny:
    cargo deny check

clean:
    cargo clean
    node -e "const fs = require('fs'); const dir = 'napi/src-js'; for (const f of fs.readdirSync(dir)) if (f.endsWith('.node') || f === 'bindings.js' || f === 'index.d.ts') fs.rmSync(dir + '/' + f, { force: true });"

alias b := build
alias c := check
alias t := test
