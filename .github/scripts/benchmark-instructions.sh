#!/usr/bin/env bash
# Count executed instructions for the criterion benchmarks and compare two runs.
#
# criterion2's `callgrind` feature marks the measured routine with Valgrind client
# requests. Running each benchmark in test mode under `valgrind --tool=callgrind
# --instr-atstart=no` then counts one iteration of the routine, not criterion's
# startup or the benchmark setup.
#
# Subcommands:
#   measure <workspace> <output-json>
#   report <base-json|-> <head-json> <output-markdown>

set -euo pipefail

usage() {
    echo "usage: $0 measure <workspace> <output-json>" >&2
    echo "       $0 report <base-json|-> <head-json> <output-markdown>" >&2
    exit 2
}

measure() {
    local workspace=${1:?missing workspace}
    local output=${2:?missing output file}
    local manifest="$workspace/Cargo.toml"
    local benches

    benches=$(cargo build --locked --release --benches -p oxstyle-benchmark \
        --features criterion2/callgrind --manifest-path "$manifest" \
        --message-format=json |
        jq -r 'select(.reason == "compiler-artifact" and .target.kind == ["bench"]) | .executable' |
        tr -d '\r')
    if [[ -z $benches ]]; then
        echo "no benchmark executable was built in $workspace" >&2
        exit 1
    fi

    local tsv
    tsv=$(mktemp)
    while IFS= read -r executable; do
        [[ -n $executable ]] || continue
        if [[ ! -x $executable ]]; then
            echo "$executable is not executable" >&2
            exit 1
        fi

        # Listing downloads and caches benchmark inputs before any count.
        echo "Listing benchmarks from $executable" >&2
        local listing names
        listing=$("$executable" --list)
        names=$(sed -n 's/: benchmark$//p' <<< "$listing" | tr -d '\r')
        if [[ -z $names ]]; then
            echo "$executable lists no benchmarks" >&2
            exit 1
        fi

        while IFS= read -r name; do
            [[ -n $name ]] || continue
            echo "Counting $name" >&2

            local log count
            log=$(mktemp)
            if ! valgrind --tool=callgrind --instr-atstart=no \
                --callgrind-out-file=/dev/null "$executable" \
                --test --exact "$name" > /dev/null 2> "$log"; then
                cat "$log" >&2
                rm -f "$log"
                echo "$name failed under Valgrind" >&2
                exit 1
            fi
            count=$(sed -n 's/^==[0-9]*== Collected : \([0-9][0-9]*\)$/\1/p' "$log" | tail -n 1)
            rm -f "$log"

            if [[ ! $count =~ ^[1-9][0-9]*$ ]]; then
                echo "Valgrind reported no instruction count for $name" >&2
                exit 1
            fi

            printf '%s\t%s\n' "$name" "$count" >> "$tsv"
            echo "$name: $count instructions"
        done <<< "$names"
    done <<< "$benches"

    local duplicates
    duplicates=$(cut -f1 "$tsv" | sort | uniq -d)
    if [[ -n $duplicates ]]; then
        rm -f "$tsv"
        echo "duplicate benchmark names: $duplicates" >&2
        exit 1
    fi

    jq -Rn '{benchmarks: [inputs | split("\t") | {key: .[0], value: (.[1] | tonumber)}] | from_entries}' \
        < "$tsv" > "$output"
    rm -f "$tsv"
}

report() {
    local base_file=${1:?missing base file}
    local head_file=${2:?missing head file}
    local output=${3:?missing report file}
    local has_base=1

    if [[ $base_file == - || ! -s $base_file ]]; then
        has_base=0
    fi

    local names
    if ((has_base)); then
        names=$(jq -rn --slurpfile base "$base_file" --slurpfile head "$head_file" \
            '((($base[0].benchmarks // {}) | keys) + ($head[0].benchmarks | keys)) | unique[]' |
            tr -d '\r')
    else
        names=$(jq -rn --slurpfile head "$head_file" '($head[0].benchmarks | keys)[]' | tr -d '\r')
    fi

    {
        echo '<!-- oxstyle-benchmark-instructions -->'
        echo '### Benchmark instructions'
        echo
        if ((has_base)); then
            echo '| Benchmark | Base | Head | Change |'
            echo '| --- | ---: | ---: | ---: |'
        else
            echo '| Benchmark | Instructions |'
            echo '| --- | ---: |'
        fi

        while IFS= read -r name; do
            [[ -n $name ]] || continue
            local head_count
            head_count=$(jq -r --arg name "$name" '.benchmarks[$name] // empty' "$head_file" | tr -d '\r')
            if ((has_base)); then
                local base_count
                base_count=$(jq -r --arg name "$name" '.benchmarks[$name] // empty' "$base_file" | tr -d '\r')
                if [[ -n $base_count && -n $head_count ]]; then
                    local change
                    change=$(awk -v base="$base_count" -v head="$head_count" \
                        'BEGIN { printf "%+.2f%%", (head - base) * 100 / base }')
                    echo "| \`$name\` | $base_count | $head_count | $change |"
                elif [[ -n $head_count ]]; then
                    echo "| \`$name\` | - | $head_count | new |"
                else
                    echo "| \`$name\` | $base_count | - | removed |"
                fi
            else
                echo "| \`$name\` | $head_count |"
            fi
        done <<< "$names"
    } > "$output"
}

case "${1:-}" in
measure)
    shift
    measure "$@"
    ;;
report)
    shift
    report "$@"
    ;;
*)
    usage
    ;;
esac
