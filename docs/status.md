# Status ledger

The orchestrator keeps this file up to date. It's the resume point after compaction or a crash: read CLAUDE.md, PLAN.md, then this file. Briefs for running tracks are in `docs/briefs/`; a stopped agent is resumed with SendMessage by its id, or restarted from its brief if its worktree is gone.

## Goal (2026-12-20)

Execute M0 through M4 (PLAN.md §8–9), fanning tracks out to worktree subagents (≤5 at once, workflows allowed). Done = the M4 gate green with evidence here. **Pause and ask the user for:** any M0 fallback (Crux 0.18, the replica daemon, egui), pulling the copy of live Ido data (M4), every M5 outward step.

Deadman: `claude-deadman-23bf0aca` (hourly watchdog; cancel with `~/.claude/skills/deadman/deadman.sh cancel 23bf0aca-2681-433e-b969-1d049cc957f5` when the goal is done).

## Current milestone: M0 (foundations and spikes)

| Track | Owner | Branch/worktree | State | Notes |
|---|---|---|---|---|
| S1 flake + workspace | orchestrator | main | done | efac0a7; T1 green (11/11 tests, clippy, fmt, nixfmt, statix, deadnix) |
| S2-mobile (ffi, Android round trip, iOS on Linux) | agent | merged | done | T1 25/25; T2 android JVM 7/7 + assembleDebug, swift-linux 17/17 (ios-build SKIP: no SDK); T3 3/3 on emulator-5582. Note for B1: a failed first Load leaves `loaded=false` forever (Idid runs unpersisted instead) |
| S2-desktop (runtime, TUI, gpui, shared replica) | agent | worktree | running (agent a10425486a58060a9) | brief docs/briefs/m0-s2-desktop.md |
| S4 old-Ido harness + HyperDB reader | agent | worktree | running (agent a6682f2b2c47c3caa) | brief docs/briefs/m0-s4-old-ido.md; image ghcr.io/idanreed/ido:0.17.0-3@sha256:cb5476… |
| R0 fork survey (docs/fork, test inventory) | agent | merged | done | 80032f1: docs/fork/*.md (10 docs), docs/test-port.md 928 rows; MCP tools/list 19/19 match live |
| M1 contract (domain/sync/store) | orchestrator | branch m1-contract-wip | in progress | crates/domain drafted: ids (fork uuidv5 scheme), LocalDate, model, fields/registers, SpaceData, errors, ops signatures. TODO: drop.rs, query.rs, recurrence.rs, capture.rs, search.rs, lib.rs (+ `pub type OrderKey = String` in order_key.rs, `Default` on Id), then crates/sync (copy Idid hlc.rs; Change{id,field,hlc}; SpaceReplica; equal-HLC tie by value; Deleted = true-wins; SyncRequest/Response with top-level server_id + dataset_id, per-space forbidden), crates/store signatures (DeviceStore incl. changes_since/local_seq/export_unsynced; ServerStore incl. users/members/invites/agents/import_dataset), ADR 0002, deviations. Then launch A-domain, A-sync; A-migrate after S4 |
| S3 Android drag | agent | worktree | running (agent a13aceef236a0b8c1) | from main 090a9a3 (S2-mobile skeleton merged early); emulator port 5584; brief docs/briefs/m0-s3-android-drag.md |

## Gate checklist (M0)

- [ ] T1 green (`nix flake check`)
- [ ] Android: emulator round-trip instrumented test (S2) and drag tests (S3)
- [x] iOS: Swift-on-Linux test over the FFI (S2): 17/17
- [ ] gpui checks on this desktop: renders on niri/Wayland; text input + IME; keymap → core command; drag → one core gesture; headless `test-support` drag; one headless-compositor screenshot from a nix app (S2)
- [ ] Shared replica: an `iwilldo add` write appears in a running TUI within 1 s, offline (S2)
- [ ] The old Ido server answers a scripted MCP session; HyperDB reader opens the dump; first `fixtures/wbd/` committed (S4)
- [x] Pin ADR exists (docs/adr/0001)

## User decisions

(none yet beyond PLAN.md)

## Blocked on user

- iOS SDK (PLAN §11.2): until `Xcode_27.1.xip` is installed via `nix run .#ios-sdk-setup`, iOS is verified only by Swift-on-Linux tests.

## Log

- 2026-12-20: **Usage limit hit.** S2-mobile merged (main). R0 merged. Still running: S2-desktop (a10425486a58060a9), S3 (a13aceef236a0b8c1), S4 (a6682f2b2c47c3caa) — resume via SendMessage if stopped. M1 contract WIP on branch m1-contract-wip. Decisions taken for the contract (to record in ADR 0002 + deviations): recurrence = fork's catch-up (no look-ahead rows; upcoming = projections), fork instance-id formula, deterministic generated values/stamps (`Hlc::generated`), daily-or-coarser rules only, generated description empty (fork), checklist copy ids uuidv5; project/section delete = trash tasks + refuse templates/inbox everywhere; move dialog appends; Today+overdue and roll-overdue are new; fork keymap wins where PLAN §5 conflicts (PLAN extras kept); MemberProfile has email; server TZ `IWILLDO_TZ` default UTC.
- 2026-12-20: S2-mobile's first three commits (ffi crate, boltffi/android nix, Android Gradle skeleton) merged early as 090a9a3 so S3 can start; T1 on main 25/25 + all checks. S3 launched.
- 2026-12-20: S1 done (T1 green). S2-mobile, S2-desktop, S4 and R0 launched in worktrees.
- 2026-12-20: goal set; deadman armed; repo initialised (S1 started by the orchestrator).
