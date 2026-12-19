# oxstyle task runner.
#
# Recipes mirror the local checks in .github/workflows/ci.yml and
# .github/workflows/security.yml. Keep them in sync when changing workflows.

[unix]
set shell := ["bash", "-euo", "pipefail", "-c"]

[windows]
set shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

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
    cargo test --locked --workspace --doc --all-features

# Install Rust and Go tools used by CI (needs Cargo and Go; install shellcheck 0.12.0 separately).
hygiene-install:
    cargo install --locked cargo-shear --version 1.14.1
    cargo install --locked typos-cli --version 1.53.0
    cargo install --locked cargo-deny --version 0.22.3
    cargo install --locked zizmor --version 1.33.1
    go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12

# Check for unused Rust dependencies.
shear:
    cargo shear --locked --deny-warnings

# Check spelling while preserving intentional malformed CSS fixtures.
typos:
    typos --config .typos.toml

# Lint GitHub Actions workflows and their scripts.
workflows:
    actionlint
    zizmor --pedantic --strict-collection --show-audit-urls=always --format=github .github/workflows
    node .github/scripts/check-workflow-scripts.mjs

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

# Check that the publishable crate can be packaged.
package:
    cargo package --locked -p oxstyle

# Build docs and deny rustdoc warnings.
[env('RUSTDOCFLAGS', '-D warnings')]
doc:
    cargo doc --locked --workspace --lib --all-features --no-deps

# The full CI quality gate, runnable locally.
check: check-versions fmt-check clippy-strict test package doc conformance-check shear typos deny workflows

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

# Run the local playground dev server.
playground:
    pnpm --dir playground dev

# --- VS Code extension -------------------------------------------------------

[working-directory: 'editors/vscode']
vscode-install:
    npm ci --ignore-scripts --no-audit --no-fund

[working-directory: 'editors/vscode']
vscode-build:
    npm run build

[working-directory: 'editors/vscode']
vscode-test:
    npm run typecheck
    npm test

vscode: vscode-install vscode-build vscode-test

# Build the server and copy it into the extension for packaging or local F5 runs.
vscode-server: build
    npm --prefix editors/vscode run stage-server

# --- Zed extension -----------------------------------------------------------

[working-directory: 'editors/zed']
zed-test:
    cargo test --locked
    cargo clippy --locked --target wasm32-wasip2 -- -D warnings
    cargo fmt -- --check

[working-directory: 'editors/zed']
zed-build:
    cargo build --locked --release --target wasm32-wasip2

zed: zed-test zed-build

# --- Neovim plugin -----------------------------------------------------------

[working-directory: 'editors/nvim']
nvim-test:
    nvim --headless -u NONE -l test/run.lua

nvim: nvim-test

# --- Release hygiene ---------------------------------------------------------

# The same check the CI `rust` job runs before anything else (cross-platform via Node).
check-versions:
    node .github/scripts/sync-cargo-version.mjs --check

# Advisory, license, ban and source checks. Needs `cargo install cargo-deny`.
deny:
    cargo deny check

clean:
    cargo clean
    node -e "const fs = require('fs'); const dir = 'napi/src-js'; for (const f of fs.readdirSync(dir)) if (f.endsWith('.node') || f === 'bindings.js' || f === 'index.d.ts') fs.rmSync(dir + '/' + f, { force: true });"

alias b := build
alias c := check
alias t := test
