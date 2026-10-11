# BevyBan

A Sokoban game built with [Bevy](https://bevy.org), plus a push-optimal solver.

| Crate | What it is |
|---|---|
| `bevyban-core` | Level model and `.xsb` parsing, shared by everything else |
| `bevyban-solver` | BFS and A* solvers, deadlock detection, heuristics |
| `bevyban-cli` | Runs the solver on level packs from the command line |
| `bevyban-game` | The Bevy game, which can also run the solver on the current level |

Level packs live in `bevyban-game/assets/levels/` (`Microban_155.xsb`, `XSokoban_90.xsb`, ...).

## Running

### Game

```sh
cargo run -p bevyban-game
```

| Key | Action |
|---|---|
| Arrows / `h` `j` `k` `l` | Move |
| `u` | Undo |
| `r` | Restart the level |
| `n` / `m` | Next / previous level |
| `p` | Next level pack |
| `s` | Cycle solver (BFS, A*) |
| `e` | Cycle A* heuristic |
| `z` | Solve the current level |
| `Esc` / `z` | Cancel a running solve |

### Solver CLI

```sh
cargo run --release -p bevyban-cli -- -p bevyban-game/assets/levels/Microban_155.xsb -l 1-10
```

| Option | Meaning |
|---|---|
| `-p, --pack <FILE>` | Level pack to load |
| `-l, --level <N\|N-M\|all>` | Levels to solve, **1-based** (default `1`) |
| `-s, --solver <bfs\|astar>` | Search algorithm (default `bfs`) |
| `--heuristic <simple\|matching>` | Lower bound for A* (default `simple`) |
| `--max-expanded <STATES>` | Give up on a level after this many expanded states |
| `--time-limit <SECONDS>` | Give up on a level after this many seconds |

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

`bevyban-solver/tests/golden.rs` checks solutions and exact search stats
(generated, expanded, visited, pruned, ...) against recorded values, and that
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

The solver has two [criterion](https://bheisler.github.io/criterion.rs/book/)
benchmarks, each running BFS and A* with every heuristic:

- `microban`: Microban levels 0-9, small and fast.
- `xsokoban`: XSokoban level 0 (about 1.5M expanded states with BFS), 10 samples.

Benchmark names count levels from 0, so `level-000` is CLI level `1`.

```sh
cargo bench -p bevyban-solver                                  # both
cargo bench -p bevyban-solver --bench microban                 # one file
cargo bench -p bevyban-solver --bench microban -- level-005    # filter by name
cargo bench -p bevyban-solver --bench xsokoban -- AStar-matching
```

Criterion's "change" column only compares against the previous run. To compare
a change against a fixed point, save a named baseline first:

```sh
git switch main   # or stash the change
cargo bench -p bevyban-solver --bench microban --bench xsokoban -- --save-baseline before
git switch -      # back to the change
cargo bench -p bevyban-solver --bench microban --bench xsokoban -- --baseline before
```

Name the benches explicitly when passing criterion options: without `--bench`,
cargo also runs the library's built-in test harness, which rejects them.

HTML reports end up in `target/criterion/report/index.html`.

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
