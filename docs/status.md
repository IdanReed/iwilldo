# Status ledger

The orchestrator keeps this file up to date. It's the resume point after compaction or a crash: read CLAUDE.md, PLAN.md, then this file. Briefs for running tracks are in `docs/briefs/`; a stopped agent is resumed with SendMessage by its id, or restarted from its brief if its worktree is gone.

## Goal (2026-12-20)

Execute M0 through M4 (PLAN.md §8–9), fanning tracks out to worktree subagents (≤5 at once, workflows allowed). Done = the M4 gate green with evidence here. **Pause and ask the user for:** any M0 fallback (Crux 0.18, the replica daemon, egui), pulling the copy of live Ido data (M4), every M5 outward step.

Deadman: **cancelled during the pause** (2026-12-20). Re-arm on resume: `~/.claude/skills/deadman/deadman.sh watchdog <session-id> 60 "<message>" /home/idan/local/projects/iwilldo`.

## PAUSED (2026-12-20, user request)

All agents stopped; deadman cancelled; emulator stopped; no containers running. To resume:
1. S2-desktop: `SendMessage` to agent a10425486a58060a9 (worktree at 5114420 "gpui test-support interaction suite", 3 uncommitted files: commit them first). It was adding a ready hook for the headless screenshot.
2. S3: `SendMessage` to agent a13aceef236a0b8c1 (worktree at 0089a96 "instrumented plan drag gestures", 1 uncommitted file). It was mutation-checking the gesture tests.
3. A-domain-core, A-domain-rec, A-sync had only just started (no commits): restart each fresh from its brief (docs/briefs/m1-a-domain-core.md, m1-a-domain-rec.md, m1-a-sync.md).
4. A-migrate: start from docs/briefs/m1-a-migrate.md when a slot is free.
5. Orchestrator next: the M2 core contract (Crux Event/CommandId/ViewModel/Effect; the fork's keymap in docs/fork/ui-commands.md is surveyed), after M1 merges.

## Current milestone: M0 (foundations and spikes) + M1 (domain, sync, storage)

| Track | Owner | Branch/worktree | State | Notes |
|---|---|---|---|---|
| S1 flake + workspace | orchestrator | main | done | efac0a7; T1 green (11/11 tests, clippy, fmt, nixfmt, statix, deadnix) |
| S2-mobile (ffi, Android round trip, iOS on Linux) | agent | merged | done | T1 25/25; T2 android JVM 7/7 + assembleDebug, swift-linux 17/17 (ios-build SKIP: no SDK); T3 3/3 on emulator-5582. Note for B1: a failed first Load leaves `loaded=false` forever (Idid runs unpersisted instead) |
| S2-desktop (runtime, TUI, gpui, shared replica) | agent | worktree | paused (agent a10425486a58060a9, at 5114420 + 3 dirty) | brief docs/briefs/m0-s2-desktop.md |
| S4 old-Ido harness + HyperDB reader | agent | merged | done | 656458a; T1 40/40 at merge (15 migrate tests), old-ido-contract check (selftest 9/9, 64-step script identical after normalisation, tools/list 19 tools); `nix run .#wbd-diff` stub green; fixtures/wbd/m0-first (7 SQLite files, 581 rows) |
| R0 fork survey (docs/fork, test inventory) | agent | merged | done | 80032f1: docs/fork/*.md (10 docs), docs/test-port.md 928 rows; MCP tools/list 19/19 match live |
| M1 contract: domain | orchestrator | main | done | 05372a9 + 6f… (query::upcoming delegate); ADR 0002, deviations order-1..sync-1; T1 on main 56/56 |
| M1 contract: sync + store | orchestrator | main | done | 4b4d8fd; T1 on main 60/60 |
| M1 A-sync (sync + store) | agent | — | paused before any commit: restart from brief | brief docs/briefs/m1-a-sync.md |
| M1 A-migrate (importer + archive) | agent | — | waiting for a slot | brief docs/briefs/m1-a-migrate.md |
| M1 A-domain-core | agent | — | paused before any commit: restart from brief | brief docs/briefs/m1-a-domain-core.md |
| M1 A-domain-rec | agent | — | paused before any commit: restart from brief | brief docs/briefs/m1-a-domain-rec.md |
| S3 Android drag | agent | worktree | paused (agent a13aceef236a0b8c1, at 0089a96 + 1 dirty) | from main 090a9a3 (S2-mobile skeleton merged early); emulator port 5584; brief docs/briefs/m0-s3-android-drag.md |

## Gate checklist (M0)

- [ ] T1 green (`nix flake check`)
- [ ] Android: emulator round-trip instrumented test (S2) and drag tests (S3)
- [x] iOS: Swift-on-Linux test over the FFI (S2): 17/17
- [ ] gpui checks on this desktop: renders on niri/Wayland; text input + IME; keymap → core command; drag → one core gesture; headless `test-support` drag; one headless-compositor screenshot from a nix app (S2)
- [ ] Shared replica: an `iwilldo add` write appears in a running TUI within 1 s, offline (S2)
- [x] The old Ido server answers a scripted MCP session; HyperDB reader opens the dump; first `fixtures/wbd/` committed (S4)
- [x] Pin ADR exists (docs/adr/0001)

## User decisions

(none yet beyond PLAN.md)

## Blocked on user

- iOS SDK (PLAN §11.2): until `Xcode_27.1.xip` is installed via `nix run .#ios-sdk-setup`, iOS is verified only by Swift-on-Linux tests.

## Log

- 2026-12-20: **Paused at the user's request**: 5 agents stopped, deadman cancelled, emulator stopped.
- 2026-12-20: sync/store contract merged (4b4d8fd, T1 60/60); A-sync launched; A-migrate waits for a free slot (5 running: S2-desktop, S3, A-domain-core, A-domain-rec, A-sync).
- 2026-12-20 (after the limit reset): resumed S2-desktop, S3, S4. S4 merged. M1 domain contract merged (T1 56/56); A-domain-core and A-domain-rec launched.
- 2026-12-20: **Usage limit hit.** S2-mobile merged (main). R0 merged. Still running: S2-desktop (a10425486a58060a9), S3 (a13aceef236a0b8c1), S4 (a6682f2b2c47c3caa) — resume via SendMessage if stopped. M1 contract WIP on branch m1-contract-wip. Decisions taken for the contract (to record in ADR 0002 + deviations): recurrence = fork's catch-up (no look-ahead rows; upcoming = projections), fork instance-id formula, deterministic generated values/stamps (`Hlc::generated`), daily-or-coarser rules only, generated description empty (fork), checklist copy ids uuidv5; project/section delete = trash tasks + refuse templates/inbox everywhere; move dialog appends; Today+overdue and roll-overdue are new; fork keymap wins where PLAN §5 conflicts (PLAN extras kept); MemberProfile has email; server TZ `IWILLDO_TZ` default UTC.
- 2026-12-20: S2-mobile's first three commits (ffi crate, boltffi/android nix, Android Gradle skeleton) merged early as 090a9a3 so S3 can start; T1 on main 25/25 + all checks. S3 launched.
- 2026-12-20: S1 done (T1 green). S2-mobile, S2-desktop, S4 and R0 launched in worktrees.
- 2026-12-20: goal set; deadman armed; repo initialised (S1 started by the orchestrator).
