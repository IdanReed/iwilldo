# Status ledger

The orchestrator keeps this file up to date. It's the resume point after compaction or a crash: read CLAUDE.md, PLAN.md, then this file. Briefs for running tracks are in `docs/briefs/`; a stopped agent is resumed with SendMessage by its id, or restarted from its brief if its worktree is gone.

## Goal (2026-12-20)

Execute M0 through M4 (PLAN.md §8–9), fanning tracks out to worktree subagents (≤5 at once, workflows allowed). Done = the M4 gate green with evidence here. **Pause and ask the user for:** any M0 fallback (Crux 0.18, the replica daemon, egui), pulling the copy of live Ido data (M4), every M5 outward step.

Deadman: `claude-deadman-23bf0aca` (hourly watchdog; cancel with `~/.claude/skills/deadman/deadman.sh cancel 23bf0aca-2681-433e-b969-1d049cc957f5` when the goal is done).

## Current milestone: M0 (foundations and spikes)

| Track | Owner | Branch/worktree | State | Notes |
|---|---|---|---|---|
| S1 flake + workspace | orchestrator | main | in progress | git init, flake (Idid layout + locks), nix/{rust,lint,verify}.nix, ADR 0001, spike core (11 tests) |

## Gate checklist (M0)

- [ ] T1 green (`nix flake check`)
- [ ] Android: emulator round-trip instrumented test (S2) and drag tests (S3)
- [ ] iOS: Swift-on-Linux test over the FFI (S2)
- [ ] gpui checks on this desktop: renders on niri/Wayland; text input + IME; keymap → core command; drag → one core gesture; headless `test-support` drag; one headless-compositor screenshot from a nix app (S2)
- [ ] Shared replica: an `iwilldo add` write appears in a running TUI within 1 s, offline (S2)
- [ ] The old Ido server answers a scripted MCP session; HyperDB reader opens the dump; first `fixtures/wbd/` committed (S4)
- [ ] Pin ADR exists (docs/adr/0001)

## User decisions

(none yet beyond PLAN.md)

## Blocked on user

- iOS SDK (PLAN §11.2): until `Xcode_27.1.xip` is installed via `nix run .#ios-sdk-setup`, iOS is verified only by Swift-on-Linux tests.

## Log

- 2026-12-20: goal set; deadman armed; repo initialised (S1 started by the orchestrator).
