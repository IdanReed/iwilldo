# M4 · H1: hardening (T3 end to end, time, flapping)

Read `docs/briefs/README.md` first. Then PLAN.md §6 (T3), §9 M4; `docs/core.md`, `docs/runtime.md`, `docs/sync.md`, `docs/server.md`; `crates/testkit`.

## Goal

The end-to-end and time-related hardening PLAN §9 M4 lists, as automated tests in T3 (`nix run .#verify-e2e`) and, where hermetic, T1: multi-device sync across every shell kind, offline/online flapping, midnight rollover of Today, DST, two desktop processes on one replica. Fix what they find, in the owning crate, with a regression test.

## You own

`crates/testkit/` (scenarios), new `nix/e2e.nix` (the T3 multi-device step), fixes in `crates/core`, `crates/runtime`, `crates/server`, `crates/store`, `crates/sync`, `crates/domain` (coordinate through the orchestrator if a shell track is active there), `docs/e2e.md`.

## Requirements

- **Multi-device e2e** (T3): one local server + dev-oidc, the Android emulator running the real app (instrumented, against the local server), a TUI and a GUI process (headless, both on `iwilldo-runtime`, separate profiles), and testkit devices. Each makes edits (create, move across days, toggle, trash/restore, template edit), they sync and converge, and live updates (SSE) arrive within a bound you state. Assert convergence by comparing every replica's materialised space.
- **Flapping**: devices go offline and online repeatedly (a proxy that drops, delays, cuts mid-response) while editing; nothing is lost or duplicated; the pending count settles to 0; no retry storm (count requests).
- **Midnight**: a device running across local midnight moves Today, generates the new day's instances once, and the overdue group updates; also when the device sleeps over midnight (time jumps).
- **DST**: spring-forward and fall-back days in America/Chicago and Europe/London for Today, the plan's weeks, recurrence (daily/weekly instances land on the right local dates), the server's `IWILLDO_TZ` generation, and the widget title.
- **Two desktop processes** on one replica with the TUI and GUI both open plus `iwilldo add` from a hotkey: edits from each appear in the other within 1 s, the session refresh is shared (F2's fix), one sync at a time.
- Everything you add to T3 must pass 3 runs in a row; report the timings.

## Verify

T1, T2, T3 green on your branch rebased on `main`, with counts and timings.
