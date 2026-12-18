#!/usr/bin/env bash
# Shared setup for the real-world oxstyle vs Stylelint benchmarks.
# shellcheck disable=SC2034 # Variables are used by the scripts that source this file.

set -euo pipefail

BENCH_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$BENCH_ROOT/../.." && pwd)"

native_path() {
    if command -v cygpath > /dev/null 2>&1; then
        cygpath -m "$1"
    else
        printf '%s\n' "$1"
    fi
}

if [[ -n "${OXSTYLE_BIN:-}" ]]; then
    OXSTYLE="$OXSTYLE_BIN"
    if [[ ! $OXSTYLE =~ ^(/|[A-Za-z]:) ]]; then
        OXSTYLE="$BENCH_ROOT/$OXSTYLE"
    fi
else
    OXSTYLE="$REPO_ROOT/target/release/oxstyle"
fi
if [[ ! -x "$OXSTYLE" && -x "$OXSTYLE.exe" ]]; then
    OXSTYLE="$OXSTYLE.exe"
fi
if [[ ! -x "$OXSTYLE" ]]; then
    echo "oxstyle release binary not found at $OXSTYLE" >&2
    echo "Run ./init.sh or: cargo build --locked --release --bin oxstyle" >&2
    exit 1
fi

STYLELINT_JS="$BENCH_ROOT/node_modules/stylelint/bin/stylelint.mjs"
if [[ ! -f "$STYLELINT_JS" ]]; then
    echo "benchmark dependencies are not installed; run ./init.sh" >&2
    exit 1
fi

OXSTYLE_NATIVE="$(native_path "$OXSTYLE")"
ROOT_NATIVE="$(native_path "$BENCH_ROOT")"
STYLELINT_JS_NATIVE="$(native_path "$STYLELINT_JS")"

OXSTYLE_CMD="\"$OXSTYLE_NATIVE\""
STYLELINT_CMD="node \"$STYLELINT_JS_NATIVE\""
