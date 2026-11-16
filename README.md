# BevyBan

A Sokoban game built with [Bevy](https://bevy.org), plus a push-optimal solver.

| Crate            | What it is                                                        |
|------------------|-------------------------------------------------------------------|
| `bevyban-core`   | Level model and `.xsb` parsing, shared by everything else         |
| `bevyban-solver` | BFS and A* solvers, deadlock detection, heuristics                |
| `bevyban-cli`    | Runs the solver on level packs from the command line              |
| `bevyban-game`   | The Bevy game, which can also run the solver on the current level |

## Setup

The toolchain is pinned in `rust-toolchain.toml` (Rust 1.99.1 with the
`wasm32-unknown-unknown` target); rustup picks it up by itself.

On NixOS, `flake.nix` provides a dev shell with that toolchain and Bevy's
native libraries (Vulkan, Wayland, ALSA, udev, …, also on `LD_LIBRARY_PATH`).
With direnv it loads on `cd` after a one-time `direnv allow`; without,
`nix develop`.

## Level packs

Level packs live in `bevyban-game/assets/levels/`. Only `easy.xsb` is in git: the
other packs belong to their authors and come from the
[Sokoban Solver Statistics](https://sourceforge.net/projects/sokoban-solver-statistics/)
collection on SourceForge, so they are gitignored and have to be copied in by
hand. The tests and benchmarks need `Microban_155.xsb` and `XSokoban_90.xsb`.

## Running

### Game

```sh
cargo run -p bevyban-game
```

| Key                      | Action                  |
|--------------------------|-------------------------|
| Arrows / `h` `j` `k` `l` | Move                    |
| `u`                      | Undo                    |
| `r`                      | Restart the level       |
| `n` / `m`                | Next / previous level   |
| `p`                      | Next level pack         |
| `s`                      | Cycle solver (BFS, A*)  |
| `e`                      | Cycle A* heuristic      |
| `z`                      | Solve the current level |
| `Esc` / `z`              | Cancel a running solve  |

### Solver CLI

```sh
cargo run --release -p bevyban-cli -- -p bevyban-game/assets/levels/Microban_155.xsb -l 1-10
```

| Option                                                                             | Meaning                                            |
|------------------------------------------------------------------------------------|----------------------------------------------------|
| `-p, --pack <FILE>`                                                                | Level pack to load                                 |
| `-l, --level <N\|N-M\|all>`                                                        | Levels to solve, **1-based** (default `1`)         |
| `-s, --solver <bfs\|astar>`                                                        | Search algorithm (default `bfs`)                   |
| `--heuristic <simple\|matching\|matching+lc\|matching+frozen\|matching+frozen+lc>` | Lower bound for A* (default `matching+lc`)         |
| `--max-expanded <STATES>`                                                          | Give up on a level after this many expanded states |
| `--time-limit <SECONDS>`                                                           | Give up on a level after this many seconds         |

Each level prints one logfmt line with the outcome and search stats:

```
level=1 solver=astar heuristic=matching solved=true moves=159 pushes=97 generated=535 expanded=121 visited=485 frontier=360 pruned=158
```

`moves` counts walking steps only; add `pushes` for the total number of steps.

Always use `--release` for real solves: the dev profile is much slower.

## Tests

```sh
cargo test                     # whole workspace
cargo test -p bevyban-solver   # solver only
```

`bevyban-solver/tests/golden.rs` checks solutions and exact search stats (generated, expanded, visited, pruned, ...)
against recorded values, and that
A* finds as few pushes as BFS with every heuristic. The XSokoban cases are
`#[ignore]`d because they are slow in debug builds; run them in release:

```sh
cargo test -p bevyban-solver --release --test golden -- --include-ignored
```

A refactor that is meant to preserve behavior must leave these stats
unchanged. The move count depends on the order pushes are generated in.

Lints and formatting:

```sh
cargo clippy --workspace --all-targets
cargo fmt --all
```

## Benchmarks

The solver has one [criterion](https://bheisler.github.io/criterion.rs/book/)
benchmark, `bevyban-solver/benches/solver.rs`. It runs every level with A* and
each heuristic that can finish it, and with BFS where BFS can finish. Levels
are grouped by what they measure, and benchmark ids read
`<group>/<pack>-<level>/<solver>`, with the CLI's 1-based level numbers:

| Group       | Measures                                                                                | Levels                                            |
|-------------|-----------------------------------------------------------------------------------------|---------------------------------------------------|
| `overhead`  | Per-solve setup cost; each solve takes 1-3 microseconds                                 | Microban 1, 2                                     |
| `heuristic` | How well the lower bound prunes; matching is 2-10x faster than the simple bound         | Microban 105, 126, 150, 145 and 146 (A* only)     |
| `conflicts` | Boxes that block each other in rows; linear conflicts prune about 8x more than matching | XSokoban 3 (A* with the matching heuristics only) |
| `volume`    | States per second where the heuristics barely prune, including the cost of matching     | Microban 98, 117, 123                             |
| `large`     | Searches of seconds and millions of states: memory and cache effects                    | Microban 139, XSokoban 1                          |

The levels were picked from a survey of all Microban levels (see below), to
cover each group with a few levels that finish in reasonable time.

```sh
cargo bench -p bevyban-solver                              # everything
cargo bench -p bevyban-solver -- heuristic/                # one group
cargo bench -p bevyban-solver -- microban-105/             # one level
cargo bench -p bevyban-solver -- astar-matching            # one solver
cargo bench -p bevyban-solver -- --test                    # run each case once
```

Criterion's "change" column only compares against the previous run. To compare
a change against a fixed point, save a named baseline first:

```sh
git switch main   # or stash the change
cargo bench -p bevyban-solver -- --save-baseline before
git switch -      # back to the change
cargo bench -p bevyban-solver -- --baseline before
```

HTML reports end up in `target/criterion/report/index.html`.

### Surveying a whole pack

Benchmarks only cover a few levels. `scripts/survey.sh` solves every level of a
pack with each solver, one process per level with a time limit, and prints one
row per run plus a summary of what was solved:

```sh
scripts/survey.sh bevyban-game/assets/levels/Microban_155.xsb 30 > before.txt
scripts/survey.sh bevyban-game/assets/levels/Microban_155.xsb 30 143-146
```

Each row is the CLI's logfmt result line with the wall time appended as
`time=…ms`. Use it to see which levels a change makes solvable, and to check
that a pruning change keeps every push count: diff two runs without the times,
e.g. `diff <(sed 's/ time=.*//' before.txt) <(sed 's/ time=.*//' after.txt)`. On Microban, levels 144 and 153 are still
unsolved
within 30 s, and 93 is solved only by A* with the matching heuristic.

## Profiling

The release profile keeps debug info (`debug = true` in the workspace
`Cargo.toml`), so release binaries can be profiled directly.

Profile on a level with enough work to sample. XSokoban level 1 (about 0.75 s
with BFS) works well; Microban levels finish too fast to give a readable profile.

### CPU: flamegraph

Uses [cargo-flamegraph](https://github.com/flamegraph-rs/flamegraph), which
runs `perf` under the hood:

```sh
cargo install flamegraph

cargo flamegraph -o flamegraph.svg -p bevyban-cli -- \
    -p bevyban-game/assets/levels/XSokoban_90.xsb -l 1
```

Open `flamegraph.svg` in a browser; clicking a frame zooms in. Add `-F 5000` to
sample more often than the default 997 Hz. The run leaves `perf.data` behind,
which you can also browse with `perf report`. For system setup (perf
permissions, symbol resolution), see the cargo-flamegraph README.

### CPU: perf directly

```sh
cargo build --release -p bevyban-cli
perf record -g ./target/release/bevyban-cli -p bevyban-game/assets/levels/XSokoban_90.xsb -l 1
perf report
```

### Memory: valgrind massif

[Massif](https://valgrind.org/docs/manual/ms-manual.html) records heap usage
over time, with the allocation call stacks. Valgrind is slow, so cap the search
with `--max-expanded`:

```sh
cargo build --release -p bevyban-cli
valgrind --tool=massif --detailed-freq=1 --depth=12 --massif-out-file=massif.out \
    ./target/release/bevyban-cli -s astar --heuristic matching \
    -p bevyban-game/assets/levels/XSokoban_90.xsb -l 2 --max-expanded 300000
```

This takes about 10 seconds. `--detailed-freq=1` records the call stacks in
every snapshot, so two runs can be compared at their peaks; by default only some
snapshots are detailed, and they land at different points in each run.

`ms_print massif.out` shows a graph and the snapshot trees, but its "(peak)"
marker can be wrong after large `realloc`s. To find the real peak and list the
largest allocation sites in it:

```sh
snap=$(awk '/^snapshot=/{s=$0} /^mem_heap_B=/{h=substr($0,12); if (h+0 > m) {m=h+0; b=s}} END{print b}' massif.out)
grep -A3 "^$snap\$" massif.out | grep mem_heap
awk -v s="$snap" '$0 == s {f=1; next} /^snapshot=/ {f=0} f' massif.out \
    | grep -E 'RawVec<|RawTable<|fixedbitset' | head -20
```

Divide the totals by the run's `visited` count to get bytes per state.
