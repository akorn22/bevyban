#!/usr/bin/env bash
# Solves every level of a pack with each solver configuration, one CLI process
# per level, and prints the CLI's logfmt result line for each run with the wall
# time appended, e.g. `level=1 solver=bfs ... time=12ms`, followed by a summary
# on stderr. Use it to check which levels a change makes solvable, or that
# pruning changes keep every push count the same: diff two runs without the
# times, e.g. `diff <(sed 's/ time=.*//' a.txt) <(sed 's/ time=.*//' b.txt)`.
#
# usage: scripts/survey.sh PACK [TIME_LIMIT_SECONDS] [FIRST-LAST]
#   e.g. scripts/survey.sh bevyban-game/assets/levels/Microban_155.xsb 30 > before.txt
set -euo pipefail

if [[ $# -lt 1 || $# -gt 3 ]]; then
    sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
fi
pack=$1
limit=${2:-30}
root=$(cd "$(dirname "$0")/.." && pwd)
cli=$root/target/release/bevyban-cli

cargo build --release --quiet --manifest-path "$root/Cargo.toml" -p bevyban-cli

if [[ $# -eq 3 ]]; then
    first=${3%-*}
    last=${3#*-}
else
    first=1
    last=$("$cli" -p "$pack" -l 1 --max-expanded 1 2>&1 >/dev/null |
        sed -n 's/^Level pack loaded: \([0-9]*\) levels$/\1/p')
fi

# Every solver and heuristic the CLI offers; extend when adding a heuristic.
configs=("astar matching+frozen+lc" "astar matching+lc" "astar matching+frozen" "astar matching" "astar simple" "bfs")

rows=$(mktemp)
trap 'rm -f "$rows"' EXIT

for config in "${configs[@]}"; do
    read -r solver heuristic <<<"$config"
    args=(-s "$solver")
    [[ -n ${heuristic:-} ]] && args+=(--heuristic "$heuristic")

    for level in $(seq "$first" "$last"); do
        start=$(date +%s%N)
        line=$("$cli" "${args[@]}" -p "$pack" -l "$level" --time-limit "$limit" 2>/dev/null |
            grep '^level=') ||
            line="level=$level solver=$solver${heuristic:+ heuristic=$heuristic} crashed=true"
        end=$(date +%s%N)
        echo "$line time=$(((end - start) / 1000000))ms" | tee -a "$rows"
    done
done

awk '
    {
        delete f
        for (i = 1; i <= NF; i++) {
            split($i, kv, "=")
            f[kv[1]] = kv[2]
        }
        c = f["solver"] (f["heuristic"] != "" ? "-" f["heuristic"] : "")
        runs[c]++
        ms[c] += f["time"] + 0
        if (f["solved"] == "true") solved[c]++
        else failed[c] = failed[c] " " f["level"]
    }
    END {
        for (c in runs)
            printf "%-16s solved %d/%d in %.1f s, not solved:%s\n",
                c, solved[c], runs[c], ms[c] / 1000, failed[c] ? failed[c] : " none"
    }
' "$rows" >&2
