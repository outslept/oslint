#!/usr/bin/env bash
# Clone the pinned benchmark projects, install Stylelint, and build oxstyle.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$ROOT/../.." && pwd)"

echo "============================================"
echo "Initializing oxstyle vs Stylelint benchmarks"
echo "============================================"
echo ""

mkdir -p "$ROOT/tmp"

clone_repo() {
    local name=$1
    local url=$2
    local tag=$3
    local dir="$ROOT/tmp/$name"

    if [[ -d "$dir/.git" ]]; then
        echo "$name repository already exists, skipping..."
    else
        echo "Cloning $name ($tag)..."
        git clone --depth=1 --branch "$tag" "$url" "$dir"
    fi
}

clone_repo bootstrap https://github.com/twbs/bootstrap.git v5.3.9
clone_repo vant https://github.com/vant-ui/vant.git 4.10.1
clone_repo animate-css https://github.com/animate-css/animate.css.git v4.1.1

echo ""
echo "Installing benchmark dependencies..."
cd "$ROOT"
npm ci --ignore-scripts --no-audit --no-fund

echo ""
echo "Building oxstyle release binary..."
(cd "$REPO_ROOT" && cargo build --locked --release --bin oxstyle)

echo ""
echo "============================================"
echo "Initialization complete!"
echo "============================================"
echo ""
echo "Run all benchmarks:"
echo "  ./bench-all.sh"
echo ""
echo "Run a single benchmark:"
echo "  cd bench-bootstrap && ./bench.sh"
echo "  cd bench-vant && ./bench.sh"
echo "  cd bench-animate && ./bench.sh"
