#!/usr/bin/env bash
# Run every real-world oxstyle vs Stylelint benchmark.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

for bench in bench-bootstrap bench-vant bench-animate; do
    echo ""
    echo "--------------------------------------------"
    echo "Running $bench"
    echo "--------------------------------------------"
    echo ""
    (cd "$ROOT/$bench" && bash ./bench.sh "$@")
done
