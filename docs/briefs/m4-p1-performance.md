# M4 · P1: performance

Read `docs/briefs/README.md` first. Then PLAN.md §9 M4 ("Performance: 5k tasks and 2 years of day lists on a mid-range phone, plus a TUI frame budget"); `docs/core.md`; Idid's `docs/perf.md` (how it measured and what it fixed).

## Goal

Measure and meet budgets with a realistic large dataset: **5,000 tasks** (a mix of todo/done/trashed, nested projects, checklists, templates) and **2 years of day lists**, plus a shared space with two members.

## You own

Benches and a dataset generator (`crates/testkit/src/bigdata.rs` or a new `crates/bench`), fixes in `crates/core`, `crates/domain`, `crates/sync`, `crates/store`, `crates/ffi`, `crates/tui` (coordinate through the orchestrator if a shell or fix track is active there), `docs/perf.md`.

## Budgets (state measured numbers against each; debug and release)

- Core start to first `Ready` view (load + materialise + search index + generation): ≤ 300 ms release on this desktop; extrapolate to a mid-range phone with the Android emulator (x86_64, KVM) as the proxy and report it.
- One edit (toggle, move, drop) to the next view: ≤ 16 ms release (one frame); the view model build alone ≤ 8 ms.
- A sync applying 1,000 remote changes: ≤ 200 ms.
- Search keystroke: ≤ 10 ms.
- TUI: a full redraw at 200×60 ≤ 8 ms; scrolling a 2-week plan with 5k tasks stays under the frame budget.
- Server: an MCP `get_agenda` over 62 days and `search` ≤ 50 ms; a sync pull from 0 of the whole dataset ≤ 1 s.
- Android: the Plan screen's first frame after start, and a long-press drag across days at 60 fps on the emulator (report jank frames from `FrameMetrics` or macrobenchmark if feasible; otherwise frame timings from the instrumented test).

Profile, fix the hot spots (incremental view-model building, cached derived counts, avoiding whole-`SpaceData` clones per operation — F1 flagged that), and add benches to a `nix run .#bench` app plus regression guards in T1 for the cheap ones.

## Verify

T1 and T2 green; the bench numbers in `docs/perf.md` with the machine and commit.
