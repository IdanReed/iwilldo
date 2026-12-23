# Performance

How fast IWillDo is on a large, realistic dataset, how that is measured, what was fixed and what is left. Budgets come from `docs/briefs/m4-p1-performance.md`.

In a release build every budget is met but one case: the first MCP read of a space after the server starts takes 81 ms (agenda) or 117 ms (search) against 50. On the Android emulator the tasks are on screen within half a second of a cold start (below); no phone has been measured.

## Dataset

`crates/bench/src/lib.rs`, deterministic from a seed (SplitMix64); `crates/bench/tests/dataset.rs` checks that and the counts.

- **Personal space**: 5,000 tasks (3,946 done, 223 in the trash, 88 overdue) over two years of day lists and the next three weeks, in 40 projects, 106 sections and nested folders; 3,620 checklist items; Markdown descriptions on 30 % of tasks; 18 recurring templates with 1,428 instances; 400 tombstones. 61,759 registers.
- **Shared space**: two members, 1,000 tasks assigned to either, both or nobody. 14,212 registers.

## Method

```sh
nix run .#bench                     # everything, about a minute after the build
nix run .#bench -- "server:"        # the rows whose name contains this
nix run .#bench -- view: --runs=3
```

`crates/bench/benches/perf.rs` drives the real code through its public API. A plain harness, no criterion: each row is the median of 7 to 25 runs after a warm-up, with the spread, the process's CPU time and the load average. The core runs in the test shell (`iwilldo_core::testing::Shell`) on the shells' real SQLite store.

| Row | What is timed |
|---|---|
| start | open the replica, load, materialise, index for search, generate due recurring tasks, the first `Ready` view |
| view | the view model alone |
| edit | the event, everything the core does before it asks the store, the next view. The core also asks for a render when the store has answered; those views cost what the "view" rows say |
| search | one keystroke to the next view |
| sync | a response with 1,000 changes of another device: parse, write to the replica database, merge, the next view. Not the network or the server |
| tui | `ui::draw` into a 200×60 test backend with nothing on it (every cell changes); "one step" is a key press through the core to the drawn screen |
| server | the MCP endpoint's handler in process (authentication, JSON, tool), and the store's sync answer with its JSON; no socket or TLS |

On a busy machine wall time says little. Compare two builds by running them in turn, and look at CPU time and the spread. The profiles behind the fixes came from callgrind, which counts instructions whatever the load (`--no-cpu` turns off the one clock valgrind can't run):

```sh
valgrind --tool=callgrind <the perf binary> --bench --no-cpu --runs=15 "view: month"
```

## Results

Medians in ms (min–max). AMD Ryzen 7 7800X3D, Linux 7.3.0, release build; the two columns ran one after the other. Before: `e6b54a0` (the app code of `0d27d2a`). After: `0a62f5d`. The machine was shared with other builds, so read a difference of a few percent as none.

| Scenario | Budget | Before | After | Load before, after |
|---|---:|---:|---:|---|
| start: replica to the first view | 300 | 359.47 (297.29–403.03) | 130.80 (129.13–135.19) | 11.29, 9.36 |
| start: of which the store's load |  | 68.39 (66.12–74.67) | 61.90 (61.66–62.24) | 11.29, 9.36 |
| view: today | 8 | 5.92 (5.59–6.25) | 1.09 (1.08–1.11) | 11.29, 9.36 |
| view: two weeks | 8 | 7.69 (6.90–11.14) | 1.42 (1.41–1.46) | 11.29, 9.36 |
| view: month | 8 | 10.96 (10.50–11.96) | 1.96 (1.95–1.99) | 11.29, 9.36 |
| view: largest project | 8 | 8.71 (8.26–10.31) | 2.17 (2.15–2.23) | 10.79, 9.36 |
| edit: toggle, today | 16 | 6.13 (5.61–9.12) | 1.20 (1.18–1.24) | 10.79, 9.36 |
| edit: toggle, two weeks | 16 | 7.37 (6.85–9.26) | 1.52 (1.51–1.59) | 10.79, 9.36 |
| edit: toggle, month | 16 | 12.10 (10.70–17.19) | 2.08 (2.05–2.16) | 10.79, 9.36 |
| edit: plan for today, two weeks | 16 | 13.94 (11.58–15.23) | 4.95 (4.92–5.01) | 10.79, 9.36 |
| edit: drop on a day, two weeks | 16 | 13.53 (11.90–15.50) | 4.31 (4.26–4.42) | 10.79, 9.36 |
| edit: move down, two weeks | 16 | 10.88 (10.13–10.98) | 4.12 (4.10–4.19) | 10.79, 9.36 |
| search: one letter | 10 | 9.70 (7.07–11.64) | 1.32 (1.30–1.36) | 10.79, 9.36 |
| search: a word | 10 | 9.77 (8.67–10.88) | 1.17 (1.16–1.18) | 10.88, 8.69 |
| search: two words | 10 | 8.42 (7.61–9.18) | 1.17 (1.17–1.21) | 10.88, 8.69 |
| sync: 1,000 remote changes to the next view | 200 | 72.61 (62.78–76.77) | 45.32 (44.57–50.88) | 10.88, 8.69 |
| tui: full redraw 200x60, today | 8 | 1.89 (1.86–2.77) | 1.84 (1.82–1.90) | 10.88, 8.69 |
| tui: full redraw 200x60, two weeks | 8 | 4.30 (4.22–4.97) | 4.27 (4.22–4.30) | 10.88, 8.69 |
| tui: one step down the plan, two weeks | 16 | 12.15 (11.89–12.84) | 6.42 (6.39–6.48) | 10.88, 8.69 |
| server: get_agenda, the next 62 days | 50 | 82.00 (81.17–89.31) | 5.38 (5.12–5.75) | 10.09, 8.69 |
| server: get_agenda, the last 62 days with done | 50 | 87.10 (86.22–88.47) | 10.36 (10.06–10.60) | 10.09, 8.69 |
| server: search | 50 | 160.96 (156.45–170.48) | 1.12 (1.11–1.16) | 10.09, 8.69 |
| server: search after 100 changes | 50 | not measured | 2.88 (2.37–3.28) | –, 8.69 |
| server: sync pull from 0 | 1,000 | 60.71 (60.48–61.36) | 61.42 (61.03–63.03) | 10.09, 8.69 |
| server: get_agenda, first of the process | 50 | not measured | 81.22 (80.54–82.33) | –, 8.69 |
| server: search, first of the process | 50 | not measured | 116.57 (115.91–118.61) | –, 8.69 |

- **`get_agenda` varies between runs of the same binary**: medians of 5.4 to 11.2 ms for the next 62 days and 10.4 to 21.2 ms for the last, at loads 4 to 12.
- **The start was over budget only under load.** On a quieter run (load 8) it took 282 ms before the fixes, within 300; the runs above and others at a higher load went from 290 to 630.
- **The first read of a space after the server starts is over 50 ms** (last rows): it still loads and parses every register. The budget is met from the second read on, also right after another device's sync.

A debug build (what `cargo run` gives) after the fixes, load 6–7: start 1,068, view 12–24, edits 12–52, search 12–13, sync 164, TUI redraw 19–42, one step 76, agenda 83–187, server search 8, full pull 631. Before them: start 2,485, view 91–210, edits 95–177, search 97–117, sync 394, agenda 645–741, server search 1,916, full pull 1,256 (load 11–28).

## Android

```sh
nix run .#android-perf              # builds the release APK with a throwaway key first
nix run .#android-perf -- speed     # compiled ahead of time, as a phone does when idle
IWILLDO_PERF_APK=<apk> nix run .#android-perf
```

The release build on the API 37 emulator (x86_64, KVM, 4 cores of the machine above, software GPU), with the large dataset put in place of its replica, signed out. "Tasks on screen" is the system's "Fully drawn" (`ReportDrawnWhen` in `MainActivity`). Frame times are `dumpsys gfxinfo`'s; "app thread" is input to sync per frame of the last 120, so without the drawing, and without the core's own work between frames (the "edit" and "view" rows above).

| Cold start, median of 8 (min–max), ms | As installed | Ahead of time |
|---|---:|---:|
| first frame | 251 (216–430) | 224 (206–247) |
| tasks on screen | 368 (307–547) | 302 (290–376) |

| As installed, ms | Frames | p50 | p90 | p95 | p99 | Janky | App thread, median (most) |
|---|---:|---:|---:|---:|---:|---:|---:|
| scrolling the plan | 406 | 16 | 16 | 16 | 32 | 9 % | 0.7 (7.5) |
| ticking 8 tasks off | 27 | 32 | 61 | 65 | 69 | 63 % | 1.0 (12.6) |
| dragging tasks | 224 | 16 | 16 | 26 | 61 | 37 % | 0.7 (6.1) |

- **60 fps holds while scrolling and dragging for nine frames in ten.** The slow ones aren't the app's thread, which never took a frame's 16 ms: the rest is the emulator drawing in software. What a phone's GPU does with it is open.
- **Unchanged rows aren't composed again** (`compose-stability.conf`, remembered row actions): the core sends a whole new view model on each render. It halved the app thread's median while ticking (2.0 to 1.0 ms); the frame times above didn't move.
- **A phone is slower.** A mid-range one's CPU takes several times as long as this machine's, so expect a start with this dataset of one to two seconds there. That is an estimate, not a measurement.

## What was fixed

| Fix | Effect |
|---|---|
| Most titles hold no Markdown and are ASCII. They skip the Markdown parser and the Unicode regexes when indexed; property tests hold the shortcuts to the full path | start 282 → 181, server search 158 → 116 |
| The start built every space's search index twice | start 181 → 146 |
| Every row's checklist count ("2/5") scanned all checklist items of the space: 84 % of a view. One pass per view counts them all | month view 10.5 → 2.0, largest project 8.5 → 2.2 |
| The server read and parsed all registers of a space on every MCP and REST request, and indexed it on every search. It now holds the last eight spaces and takes over what the log has since (`crates/server/src/space.rs`, `Held`) | agenda 82 → 5, search 116 → 1 |

`crates/bench/tests/guards.rs` holds these in T1. It counts allocations, which don't vary with load, and gives the view nearly five times its measured CPU time (best of seven). Each guard was seen to fail with its fix taken out.

## Remaining hot spots

Only the server's first read is over a budget.

- A drop, move or plan builds the whole screen model again before and after the change to place the focus. Of the event's own work (without the next view), `query::plan`, `query::section_items` and the like are most; `Batch::new` (`crates/domain/src/ops/place.rs`), which clones the whole `SpaceData`, is about a sixth.
- `query::plan` and `query::agenda` scan every task once per day shown. With one pass for all days, `get_agenda` over the next 62 days took 4.5 to 4.8 ms; the change isn't in, as no budget needs it.
- `query::section_items` scans every task per section of the shown project, and the folder counts walk the tree once per folder.
- `registers::load_replica` parses each register's JSON: half of the start, and most of the server's first read.
- Descriptions with lists or links still go through the Markdown parser when indexed.
- The TUI's redraw takes 4 ms for the two-week plan against 2 ms for today; it was not profiled.
