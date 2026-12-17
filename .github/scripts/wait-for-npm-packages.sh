#!/usr/bin/env bash
# Wait until npm serves the version of every package tarball passed on the command line.
# Used after publishing the native binding tarballs and before publishing the root package.

set -euo pipefail

if [[ $# -eq 0 ]]; then
    echo "usage: $0 <package.tgz>..." >&2
    exit 2
fi

for tarball in "$@"; do
    spec=$(tar -xOf "$tarball" package/package.json | jq -r '.name + "@" + .version')
    version=${spec##*@}
    available=false

    for _ in {1..60}; do
        published=$(npm view "$spec" version 2> /dev/null | tr -d '\r' || true)
        if [[ $published == "$version" ]]; then
            available=true
            break
        fi
        sleep 5
    done

    if [[ $available != true ]]; then
        echo "$spec did not become available on npm" >&2
        exit 1
    fi
    echo "$spec is available on npm"
done
