#!/usr/bin/env bash
set -euo pipefail
# shellcheck disable=SC1091
source "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/common.sh"

if [[ ! -d "$BENCH_ROOT/tmp/animate-css" ]]; then
    echo "Animate.css repository is missing; run ./init.sh from $BENCH_ROOT" >&2
    exit 1
fi

CONFIG="$ROOT_NATIVE/bench-animate/.stylelintrc.json"
TARGETS="\"$ROOT_NATIVE/tmp/animate-css/source/**/*.css\""

echo "============================================"
echo "Animate.css Benchmark"
echo "============================================"
echo ""

hyperfine -w 1 -i "$@" \
    -n oxstyle "$OXSTYLE_CMD --config \"$CONFIG\" $TARGETS" \
    -n stylelint "$STYLELINT_CMD --config \"$CONFIG\" $TARGETS"
