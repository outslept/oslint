#!/usr/bin/env bash
# Shared setup for the real-world oslint vs Stylelint benchmarks.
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

if [[ -n "${OSLINT_BIN:-}" ]]; then
    OSLINT="$OSLINT_BIN"
    if [[ ! $OSLINT =~ ^(/|[A-Za-z]:) ]]; then
        OSLINT="$BENCH_ROOT/$OSLINT"
    fi
else
    OSLINT="$REPO_ROOT/target/release/oslint"
fi
if [[ ! -x "$OSLINT" && -x "$OSLINT.exe" ]]; then
    OSLINT="$OSLINT.exe"
fi
if [[ ! -x "$OSLINT" ]]; then
    echo "oslint release binary not found at $OSLINT" >&2
    echo "Run ./init.sh or: cargo build --locked --release --bin oslint" >&2
    exit 1
fi

STYLELINT_JS="$BENCH_ROOT/node_modules/stylelint/bin/stylelint.mjs"
if [[ ! -f "$STYLELINT_JS" ]]; then
    echo "benchmark dependencies are not installed; run ./init.sh" >&2
    exit 1
fi

OSLINT_NATIVE="$(native_path "$OSLINT")"
ROOT_NATIVE="$(native_path "$BENCH_ROOT")"
STYLELINT_JS_NATIVE="$(native_path "$STYLELINT_JS")"

OSLINT_CMD="\"$OSLINT_NATIVE\""
STYLELINT_CMD="node \"$STYLELINT_JS_NATIVE\""
