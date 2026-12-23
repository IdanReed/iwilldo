# Status ledger

The orchestrator keeps this file up to date. It's the resume point after compaction or a crash: read CLAUDE.md, PLAN.md, then this file. Briefs for running tracks are in `docs/briefs/`; a stopped agent is resumed with SendMessage by its id, or restarted from its brief if its worktree is gone.

## Live since 2026-12-22 (server v0.1.0, desktop 0.4.0)

- **Server:** `https://iwilldo.svc.idanreed.com`, image `ghcr.io/idanreed/iwilldo-server:0.1.0`, deployed from BBS `44206c0` (its `stacks/iwilldo`, not this repo's `deploy/` drafts, is what runs). It starts empty; Ido is untouched.
- **Desktop:** the user's PC gets `iwilldo`, `iwilldo-desktop` and `iwilldo-quick-add` from this flake through home-manager. A new version there = push main, bump the `iwilldo` input in BBS, `home-manager switch`.
- **Sign-in:** the user has signed in and synced a test task from a real device.
- **Windows:** tag `desktop-v0.4.0` is released and in the Scoop bucket `IdanReed/scoop-bucket` (docs/windows.md "Releases").
- **0.3.0** was the first feedback round (docs/briefs/feedback.md), **0.4.0** the round after it (docs/briefs/round2.md): the capture sheet, one wording in every shell, the review's findings. Android and iOS have both rounds on main, not released (no signing key, no SDK).
- **Layout:** the projects-left / plan-right layout (docs/layout.md) is on main for every shell. The SwiftUI views are only parsed: no SDK.
- T3 `e2e-multi-device`: green 5 of 5 on a cold emulator, 13 checks each (branch `drag`, merged). A drag now moves the task it was pressed on when a sync changes the list; the driver scrolls to its row and looks before it presses; live updates are timed once the phone has signed in, limit unchanged. The whole `verify-e2e` passes in one run (2026-12-23).
- **Waiting for the user's explicit go:** copying live Ido data (M4 dry run, M5 migration), switching Claude Code's MCP, retiring Ido, the Xcode SDK, the Android signing key.

## Goal (2026-12-20)

Execute M0 through M4 (PLAN.md §8–9), fanning tracks out to worktree subagents (≤5 at once, workflows allowed). Done = the M4 gate green with evidence here. **Pause and ask the user for:** any M0 fallback (Crux 0.18, the replica daemon, egui), pulling the copy of live Ido data (M4), every M5 outward step.

**Takeover (2026-12-22):** the orchestrator is now session `b4347e58-ac9e-422a-847a-bd7fdf5aca68`. The previous one (`23bf0aca`) is idle and its watchdog is gone. P2, P3, P4, F3 and H1 were finished by their agents and are merged on the branches below.

## Current milestone: M5 step 1 (server + desktop) and the new layout, ahead of the rest of M3/M4

The user asked for the server, the GUI and the TUI in their hands first; mobile follows. Branches:

- `integrate` = m2 + F3 + P3 + H1: becomes main once T2 is green; the server is released from it.
- `layout` = `integrate` + P2 + P4 + the layout contract (`docs/layout.md`, brief `docs/briefs/layout.md`). Tracks `layout-core`, `layout-tui`, `layout-gui` branch from it. It reaches main when Android and iOS build against the new contract.

| Track | Owner | Branch/worktree | State | Notes |
|---|---|---|---|---|
| S1 flake + workspace | orchestrator | main | done | efac0a7; T1 green (11/11 tests, clippy, fmt, nixfmt, statix, deadnix) |
| S2-mobile (ffi, Android round trip, iOS on Linux) | agent | merged | done | T1 25/25; T2 android JVM 7/7 + assembleDebug, swift-linux 17/17 (ios-build SKIP: no SDK); T3 3/3 on emulator-5582. Note for B1: a failed first Load leaves `loaded=false` forever (Idid runs unpersisted instead) |
| S2-desktop (runtime, TUI, gpui, shared replica) | agent | merged | done | c20f953; T1 109/109 at merge; T2 3 steps (desktop-shot 1280×800, desktop-wayland-e2e 3/3). gpui checks: 1 render on niri pass (live, 0.79 s, no screenshot for privacy), 2 text input pass / **IME manual-needed**, 3 keymap pass, 4 drag→one event pass (real binary 5/5), 5 test-support drag pass, 6 headless shot pass. Shared replica: 400 runs worst 7.27 ms, 3,600 concurrent writes nothing lost, TUI-in-pty 100 runs worst 19.14 ms |
| S4 old-Ido harness + HyperDB reader | agent | merged | done | 656458a; T1 40/40 at merge (15 migrate tests), old-ido-contract check (selftest 9/9, 64-step script identical after normalisation, tools/list 19 tools); `nix run .#wbd-diff` stub green; fixtures/wbd/m0-first (7 SQLite files, 581 rows) |
| R0 fork survey (docs/fork, test inventory) | agent | merged | done | 80032f1: docs/fork/*.md (10 docs), docs/test-port.md 928 rows; MCP tools/list 19/19 match live |
| M1 contract: domain | orchestrator | main | done | 05372a9 + 6f… (query::upcoming delegate); ADR 0002, deviations order-1..sync-1; T1 on main 56/56 |
| M1 contract: sync + store | orchestrator | main | done | 4b4d8fd; T1 on main 60/60 |
| M1 A-sync (sync + store) | agent | merged | done | a52a12c; T1 541/541; **PROPTEST_CASES=10000: 129/129 passed** (convergence across restores 614 s, full sync round 472 s, dataset resets 406 s, isolation 124 s); fork change/entry-merge/HLC tests ported; local check: all 3 wbd fixtures import through ServerStore and materialise identically. Follow-up by the orchestrator: StoreError::Invalid, HLC counter carry, Store::SyncRequest; deviations trash-2, sync-2, hlc-2 |
| M1 A-migrate (importer + archive) | agent | merged | done | 21dd2bb + 1856198 (store round trip: all 3 fixtures through ServerStore::import_dataset + space_replica, validate incl. drift); T1 542/542; fixtures m0-first, m1-nesting, m1-shared with goldens; docs/migration.md; deviations mig-1..7 |
| M2 contract (core events/commands/VMs/effects, management API, ADR 0003) | orchestrator | main | done | merged after m0; T1 on the branch 109/109. Spike core now `iwilldo-spike-core` (crates/spike), used by ffi/runtime/tui/desktop until B4/B5 move them. M2 briefs in docs/briefs/m2-*.md; tracks start as M1 lands (B1a/B1b/B2/B3 need domain+store bodies) |
| M2 B3 MCP + REST + wbd-diff | agent | merged | done | 78eab2d + cherry-picks f947136, efc1581 (T4 + replay against the real server; migration round trip). Hand-rolled MCP transport (rmcp can't match the fork; ADR 0001 updated). **T4 on b3-int-tmp (main+B2+B3): 2000 cases / 55,484 steps, 0 differ, seed 20261223; migration round trip 2000 cases / 10,981 reads, 0 differ.** T1 replay 16 cases. Deviations mcp-1..5, rest-1..6. Open: revisit sched-1 (explicit first/last on the current day should move: F2), create_project without default sections (F2) |
| M2 B1a core data half | agent | merged | done | b756828 + 74452ab (testing re-export); T1 633/633; 164 core tests (91 data); fake shell iwilldo_core::testing; seam additions for B1b; deviations undo-2, undo-3, sync-3. Gaps: no core-side request timeout (shells/runtime must time out); data VM parts are insta-only (not exported) |
| M2 B1b core UI half | agent | merged | done | bfaeaf4 + d2d6c1d; T1 645/645 (175 core); 56 VM fixtures through the real core (54 changed: ids, real data parts, clicks select projects, 1 wrong old fixture fixed; all reviewed), 12 e2e ui flows; docs/core.md folded. Orchestrator: widget title blank before the first clock reading (app__loading, diff viewed). Open: no keyboard command to unfold a section's done tasks (M3) |
| M2 B2 server + dev-oidc + image | agent | merged | done | c5fa2d4 (with B3); T1 on main 782/782 all checks incl. server-smoke + server-image. Follow-ups (track F2): purge all spaces (ServerStore::space_ids now exists), reset-dataset restores every inbox, agent CLI by username, upsert_user email_verified wiring after F1, monotonic uuidv7 ServerIds, spaces_of → SpaceInfo |
| M2 B4 runtime + config + testkit + desktop shells | agent | merged | done | b0fb531; T1 832/832 (99 B4 tests); T2 3 steps incl. desktop-shot + desktop-wayland-e2e 4/4; **testkit 6/6 against the real server** (2 users + shared space + 2nd device = the gate; offline edits + restart; server restore; dataset reset; 2 processes on one replica + phone; token refresh rotation); shared replica worst 17–20 ms, 180/180 captures under 6 concurrent `iwilldo add`. Shells minimal (M3 C1/C2). Contract request: Feed carries the replica's outbox length (pending count across processes) → F2 |
| M2 B5 mobile bridge (ffi + Android/iOS on the new core) | agent | merged | done | 446c0c6; ffi on iwilldo-core (6 shell effects, Store worker on DeviceStore incl. SyncRequest/ChangesSince/Reset, files_dir, seed_local_space); codegen 77 types; Android Core.kt + handlers + HomeScreen + plan drag on PointerEvent.Drop with ids; iOS IWillDoKit handlers + SwiftUI (parse-only); crates/spike deleted. ffi 20/20. Sign-in, widgets, share target, WorkManager, Roborazzi = M3 |
| M2 review | agent | merged | done | 45262ab docs/reviews/m2.md: 8 findings — 1 high (desktop processes sign each other out on refresh rotation), 2 medium (SSE stops ~6 min after a refresh; undo/redo bypasses delete rules), 5 low |
| M2 F2 fix round (M2 1–8, M1 #2, integration follow-ups) | agent | merged | done | 752b34d (main's tree = F2's verified tip d8caefe). All 8 M2 findings + M1 #2 fixed with fail-before tests (shared session lock + adopt; token refresh timer + EventsRefused; undo through delete rules; no-space fuzz; clock_drift + Restamp both ways; keep refresh token on 401; upkeep hints; sync.lock round). Integration follow-ups done; sched-1 removed (now matches the fork); 10 of 12 shell requests (left for K1: ViewModel.account, ViewModel.commands). **Evidence on that tree:** T2 `nix run .#verify` 3 steps passed (nextest 961/961 in the full run; android 202/202 + 127 goldens; swift 103/103; desktop goldens 112/112; Wayland e2e 5/5); **T4 `wbd-diff --cases 2000 --seed 20261224`: 2000 cases / 55,285 steps 0 differ; migration round trip 2000 / 10,972 reads 0 differ**; PROPTEST_CASES=10000 sync+store 145/145 |
| M3 C1 TUI | agent | merged | done | 5a98e38 (main's tree = C1's verified tip). Full TUI column of the §5 matrix with a test per row (docs/tui.md checklist); config [layout]/[theme]/[defaults]; CLI login/logout/sync/status/add; `live` tests against the real server by keys; nix/tui.nix (tui-shots = T5, check tui-hm-module); hm-module.nix with quick add (sway/niri-flake bindings or snippets). **T2 `nix run .#verify` 3 steps passed: T1 nextest 1001/1001, android 202/202 + 127 goldens + release selftest 4/4, swift 103/103, desktop goldens + Wayland e2e 5/5; T5 tui-shots 117 images.** Orchestrator: flake `homeManagerModules.default`, docs/install.md [CONFIRM]s for C1 resolved. Gaps: account summary via Settings until K1's ViewModel.account; $EDITOR handoff not tested in a pty; narrow detail pane cut off |
| M3 C2 GUI | agent | merged | done | 6b13cd3; T2 on main: desktop-goldens 112/112, desktop-wayland-e2e 5/5 (incl. the quick-add popup), android 38/38, swift 103/103; desktop 74 tests; T5: 112 GUI shots. Dialogs/lists custom-drawn (decisions in docs/desktop.md). Core requests (ChoiceVm.command, member ids, EditingVm.above, ToggleDoneFold) → F2 |
| M3 C3 Android | agent | merged | done | (merge after 6b13cd3); **T2 on main:** android JVM 202/202, Roborazzi 127 goldens, assembleDebug, swift 103/103, desktop goldens 112/112, Wayland e2e 5/5; **T3 on main:** android-test-e2e 31/31 on emulator-5582 + server check 1/1. T5: 127 Roborazzi + 25 emulator shots. Gaps: TalkBack move actions; tree-node drag (menus instead). Core requests (member ids, mobile paste target) → F2 |
| M3 C4 iOS | agent | merged | done (SDK-blocked parts) | 0792cea; T2 on main green (swift-linux 103/103, ios-build SKIP); all 56 fixtures through screen digests + invariants + key facts; SwiftUI app, read-only widget, share extension (queues captures in the App Group until the app opens), ASWebAuthenticationSession, BGAppRefresh — syntax-checked only until the Xcode SDK. Core requests (default-assignee ids, PointerEvent::Run, ViewModel.commands, ChoiceVm.hint, SourceEntryVm.draggable) → F2 |
| M4 S1 server security review | agent | merged | done | docs/reviews/m4-security.md: 0 critical/high, 1 medium (unauthenticated 16 MiB JSON parsed before auth → memory blow-up), 5 low (cursor-past-end server-id rotation by any user; no timeouts; no rate limit / stream cap; server clock shared across spaces; world-readable DB/archive), 2 info. Fix round F3 (brief docs/briefs/m4-f3-security-fixes.md) after F2 merges. M5 deployment checks listed in the review |
| M5-prep D1 deploy drafts (repo-only) | agent | merged | done | deploy/ + .github/workflows/release.yml + docs/deploy.md (M5 runbook, 28 [CONFIRM] items in its table) + docs/install.md. Checked locally: compose up healthy (uid 1000, ro root, cap_drop), Caddy validate + 20/20 checks through it (413 at 1 MiB MCP/REST, header stripping, SSE), blueprint vs Authentik 2026.8.5 schema 0 problems, actionlint/yamllint clean. Gaps: no android-release app/signing yet (Idid's to copy); F3 compose vars commented out |
| M3 T5 UX review | agent | merged | done (all 3 Linux shells) | b4894ca + 5444d03 docs/reviews/m3-ux.md. 0 blockers. GUI 3 major/10 minor/10 polish; Android 1/10/9; TUI 1 major (plan titles cut to 6–9 cells with a side pane) /4/9 (tui-shots 117 images); cross-shell 0/5/8 (X1–X13, core text → K1). Fix rounds: P2 GUI, P3 Android, P4 TUI, K1 core text |
| M3 P4 TUI polish | agent | merged | done, on `layout` (D3–D14 still open) | brief docs/briefs/m3-p4-tui-polish.md |
| M3 P3 Android polish | agent | merged | done, on `integrate` | brief docs/briefs/m3-p3-android-polish.md |
| M3 P2 GUI polish | agent | merged | done, on `layout` | brief docs/briefs/m3-p2-gui-polish.md |
| M4 F3 security fix round | agent | merged | done, on `integrate` | brief docs/briefs/m4-f3-security-fixes.md; owns server, store/server.rs, migrate, nix/server.nix |
| M4 H1 hardening (T3 e2e, time, flapping) | agent | merged | done, on `integrate` | briefs m4-h1-hardening.md + m4-h1-ownership.md; emulator 5586 |
| Layout: core | agent | worktree `layout-core` | merged, released in 0.2.0 | brief docs/briefs/layout.md |
| Layout: TUI | agent | worktree `layout-tui` | merged, released in 0.2.0 | brief docs/briefs/layout.md |
| Layout: GUI | agent | worktree `layout-gui` | merged, released in 0.2.0 | brief docs/briefs/layout.md |
| K1 core text batch | — | — | in round 2 (docs/briefs/round2.md) | brief docs/briefs/m3-k1-core-text.md: X1–X13, ViewModel.account, ViewModel.commands, hint out of ChoiceVm.detail, shells' core requests |
| M4 P1 performance | agent + orchestrator | merged | done (no phone measured) | docs/perf.md; after 0.4.0, so not released. The server part (spaces kept in memory, reviewed for membership) needs a server release, which is an [APPROVAL] step |
| Round 3: leftovers | orchestrator | merged | done, not released | TUI project names beside the detail, no panic in tiny windows; quick add shows the folders of same-named projects; `nix run .#android-perf`. `verify` and `verify-e2e` green as whole runs (13/13 multi-device). Held for the user's feedback on 0.4.0 |
| Round 2: core, gui, tui, mobile | agents | merged, released in 0.4.0 | done | 1288 tests; multi-device e2e 13/13 (its drivers still typed the pre-0.3.0 quick-add line, so it could not pass from 0.3.0 until now); iOS views parsed only |
| Round 2: review fixes (quick add) | agent | merged | done | five findings of the pre-release review, released in 0.4.0; open: the detail's buttons act on the whole selection (the user decides) |
| M5-prep D2 Android release build (local only) | agent | merged | done | f34542a: `nix run .#android-release` (signed APK from IWILLDO_RELEASE_PROPERTIES, refusals before build, debuggable/ABI/signer checks after), T1 check android-release-signing 18/18, T2 android-release-selftest 4/4; throwaway-signed release APK installed and ran on the emulator. Pin `releaseCertSha256` is [CONFIRM] until the user creates the real key |
| M1 A-domain-core | agent | merged | done | f978008; T1 at merge 232/232 (139 domain); proptests 3k–20k cases; test-port: 60 ported (24 adapted), 3 skipped, 2 waiting for A-domain-rec; deviations order-3, sched-1, del-1b, trash-1 added. New public helpers: SpaceData::applied/kind_of, order_key::{is_canonical_key,keys_between,plan_move_by}, drop::paste_copies, query::{ancestors,project_counts,day_counts,default_member_name}. `query::agenda`'s `today` param now unused (fork: overdue = todo before `from`) |
| M1 A-domain-rec | agent | merged | done | 642108b; T1 309/309 at merge (216 domain); parity goldens from the fork's own code: rrule expansion 1,062 cases, toText 70, searchSpace 59 queries on 900 tasks (incl. the 500-row cap); proptests (idempotent generation, identical replicas, never regenerate known ids, index == rebuild). Test-port 30 ported (9 adapted), 7 skip; :522 ported by the orchestrator with the id guard. Deviations rec-4b, rec-2b, search-2. Additive API: recurrence::generate_template, search::highlights. Callers stamp Generated.writes with Hlc::generated(date) and checkpoints with their own tick |
| S3 Android drag | agent | merged | done | d7ad723; T2 on branch: android JVM 30/30 + assembleDebug, swift 17/17; T3 12/12 on emulator-5584; PlanDragTest 20 runs 180/180; 5 mutation checks caught. Hand-rolled long-press detector (Initial pass), nearest-centre drop rule. M2 note: drops must carry ids (the M2 contract's Pointer::Drop does) |

## Gate checklist (M2) — done, tagged m2

PLAN §9 gate items all met. After B5: **T2 on main** (verify 3 steps: flake check, android JVM 38/38 + assembleDebug, swift-linux 30/30 (ios SKIP), desktop-wayland-e2e 4/4) and **T3 on main** (`nix run .#verify-e2e`: android-test-e2e on emulator-5582 13/13). Review + fix round done (F2 merged 752b34d; T2 + T4 evidence in the F2 row). **T3 on main at 752b34d: `nix run .#verify-e2e` → android-test-e2e 31/31 on emulator-5582 + server check 1/1, verify-e2e 1 step passed, exit 0.** **Tagged m2 at 752b34d.**


- [x] T1 green on main (782/782 after B2+B3)
- [x] T2 green on main (b0fb531+): verify 3 steps — flake check 832/832, android JVM 30/30 + assembleDebug, swift-linux 17/17 (ios-build SKIP: no SDK), desktop-verify-t2
- [x] 2 testkit clients and the server converge (B4: testkit 6/6 against the real server)
- [x] T4 0 diffs over 2k cases: main, seed 20261222: 2000 cases / 55,142 steps 0 differ; migration round trip 0 differ

## Gate checklist (M1)

- [x] T1 green (541/541 on main after A-sync)
- [x] Ported fork tests pass (domain 60+30 ported, sync/store rows ported; test-port.md)
- [x] Proptests green at 10k cases (129/129)
- [x] Importer goldens pass + the ServerStore round trip (1856198)
- [x] `/code-review high` on domain/sync/store/migrate: docs/reviews/m1.md (94e3b09): 11 findings — 1 high (orphans after concurrent deletes), 3 medium (clock skew blocks a device; re-key reverts concurrent moves; deep nesting stack overflow), 7 low
- [x] Fix round F1 merged (81bec19): findings 1, 3–11 fixed, each with a fail-before/pass-after test; T1 855/855; PROPTEST_CASES=10000 372/372 (327 s). Finding 2 (clock skew) carried to F2. **Tagged m1.**

## Gate checklist (M0) — done, tagged m0

- [x] T1 green (`nix flake check`): all checks passed on main c20f953
- [x] Android: emulator round-trip instrumented test (S2: 3/3) and drag tests (S3: 9 gesture tests, 180/180 over 20 runs)
- [x] iOS: Swift-on-Linux test over the FFI (S2): 17/17
- [x] gpui checks on this desktop (S2-desktop): 5 of 6 automated pass; the live-IME part of check 2 is a manual check for the user (no IME daemon here), not a failure — no egui fallback
- [x] Shared replica: an `iwilldo add` write appears in a running TUI within 1 s, offline (worst 19.14 ms over 100 TUI runs) — no daemon fallback
- [x] The old Ido server answers a scripted MCP session; HyperDB reader opens the dump; first `fixtures/wbd/` committed (S4)
- [x] Pin ADR exists (docs/adr/0001)

## User decisions

- **2026-12-22, layout:** tasks only ever move from projects to today or another day. Left: Projects, Stash, Inbox. Right: a planning window for Today, week, 2 weeks or month, with vertical weeks. Adjustable divider, and a horizontal split. The stash can still open beside a project. Spec: docs/layout.md.
- **2026-12-22, order:** deploy the server and the desktop app and TUI first, mobile after.
- **2026-12-22, approvals:** pushing to the private Forgejo repo and the public GitHub repo; deploying the server and the desktop apps beside Ido. **Not** covered: copying live Ido data, migrating, or changing or stopping Ido (PLAN M5 steps 3–4).

## Blocked on user

- **Android release key (M5):** create the release keystore outside the repo and back it up (steps in docs/android.md "The keystore": a new IWillDo key, or Idid's), then the orchestrator commits its certificate fingerprint as `releaseCertSha256` in nix/android.nix. CI refuses to build a release until then.

- **Migration identity check (before the M4 dry run / M5):** D1 found Authentik's default `email` scope mapping returns `email_verified: false` since 2025.10 (true through 2025.8). IWillDo binds an imported Ido user at first sign-in by OIDC subject, else by *verified* email (mig-8). So either Ido's Authentik provider uses `sub_mode = hashed_user_id` (the same subject for every provider: then subjects match and nothing else is needed), or the `iwilldo` provider's email mapping must return `email_verified: true` (safe only while users can't change their email), or the operator binds by hand (docs/migration.md). Needs checking in Authentik [CONFIRM 12–14 in docs/deploy.md].
- **Partner's iPhone:** with a free Apple ID, SideStore + Idid + IWillDo use all 3 active app slots, and IWillDo needs 3 App IDs/week (app, widget, share extension). Dropping the share extension saves one App ID.

- **iOS App IDs:** IWillDo uses 3 of the free Apple ID's 10 App IDs per week (app, widget, share extension), not 2 as PLAN §11.3 says. If that's too many, the share extension can be dropped from `shells/ios/xtool.yml` (documented in docs/ios.md).

- **Manual IME check (non-blocking):** type Japanese (or any IME input) into `iwilldo-desktop`'s add field with fcitx5/ibus running; steps in `docs/spikes/s2-desktop.md`. Everything else in gpui check 2 is automated and green.

- iOS SDK (PLAN §11.2): until `Xcode_27.1.xip` is installed via `nix run .#ios-sdk-setup`, iOS is verified only by Swift-on-Linux tests.

## Log

- 2026-12-22: takeover; F3/P3/H1 merged on `integrate`, P2/P4 on `layout`; layout contract written; core, TUI and GUI tracks launched; BBS change prepared in a clean checkout.
- 2026-12-21 evening: F2 merged (752b34d); T3 on main green; **tagged m2**. Launched F3, H1, P2 (5 agents with C1, P3).
- 2026-12-21 ~19:00: C1 (TUI) found stalled (no change since 12:40); stopped and resumed by message with its 3 uncommitted files to commit first. Stopped a leftover iOS shell. F2 in its final T4. P3 progressing.
- 2026-12-21: D1 merged (deploy drafts, runbook, install guide; repo-only). Two user-facing items recorded under Blocked on user (identity binding at migration; iPhone app slots).
- 2026-12-21: C3 (Android) merged; T2 + T3 green on main (android 202/202 + 127 goldens; emulator 31/31 + server check). M3 left: C1 (TUI), then the T5 review and the manual passes.
- 2026-12-21: C2 (GUI) merged (6b13cd3); T2 on main green (goldens 112/112, Wayland e2e 5/5). F2 now carries 11 additive core requests from C1/C2/C4. M4 S1 security review merged (8c3e0f3); F3 brief written.
- 2026-12-21: C4 (iOS) merged (0792cea); T2 on main green (verify 3 steps; swift-linux 103/103). C4's 4 core requests → F2.
- 2026-12-21 ~16:30: fourth usage limit stopped F2, C2, C3, C4 (C1 still alive); resumed each by message; F2 and C3 told to commit their uncommitted work first. C1's five core requests (ChoiceVm.id/command, Date.error, CopyToken, ViewModel.account + distinct pending count) batched into F2.
- 2026-12-21: F1 merged (81bec19), deviations orphan-1/text-1/mig-8; T1 green; **tag m1**. F2 launched.
- 2026-12-21: M2 review merged (45262ab). M3 started early (shell paths are disjoint from the fix rounds): C1–C4 launched. F2 brief written; F2 starts when F1 merges.
- 2026-12-21: B5 merged (446c0c6), spike crate gone; T2 + T3 green on main (android 38/38, swift 30/30, desktop e2e 4/4, emulator 13/13).
- 2026-12-21: B4 merged (b0fb531) + per-crate clippy fix; **T2 green on main**. M2 PLAN gate met (T1, T2, testkit convergence, T4). M2 review launched (agent a5e726377ba8499d5 → docs/reviews/m2.md).
- 2026-12-21: **T4 on main green:** `nix run .#wbd-diff -- --cases 2000 --seed 20261222 --jobs 5` → 2000 cases (55,142 steps) 0 differ; migration round trip 2000 cases (10,684 reads) 0 differ, 0 skipped; exit 0. Third usage limit stopped F1/B4/B5; resumed; F1 authorised to update B2/B3's upsert_user call sites (email_verified) in its own commit.
- 2026-12-21: B2 + B3 merged (c5fa2d4, 78eab2d) with B3's real-server T4 commits; tests use the full router; T1 782/782. T4 2000-case run on main started (scratchpad/orch/t4-main.log).
- 2026-12-21: B1b part 2 merged (d2d6c1d) + widget title fix; T1 645/645. **Core complete.**
- 2026-12-21: B2 reported (done; merges with B3). Orchestrator added ServerStore::space_ids + user_by_username (store 56/56).
- 2026-12-21 ~06:30: second usage limit stopped all 5 (reviewer, B1b, B2, B3, B4); resumed each by message after the reset; worktrees intact, B2's stray merge gone.
- 2026-12-21: B1a merged (b756828), T1 633/633; B1b resumed for part 2; B4 told.
- 2026-12-21: A-migrate round trip merged (1856198), T1 green. M1 review launched. B2's worktree had an uncommitted merge of B3's branch (B2's own integration attempt; B3 confirmed not its); B2 told to abort and use a throwaway worktree; rule added to docs/briefs/README.md.
- 2026-12-21: A-sync merged (a52a12c) + contract follow-ups (StoreError::Invalid, HLC carry, Store::SyncRequest); T1 541/541. B1a, B2, B4 told; A-migrate resumed for the store round trip.
- 2026-12-21: B1b part 1 merged (bfaeaf4), T1 green; B1a told B1b's seam additions.
- 2026-12-21: A-migrate merged (21dd2bb), T1 green; deviations mig-1..7. B2 launched.
- 2026-12-21 ~01:30: usage limit stopped all 5 agents (A-sync, A-migrate, B3, B1a, B1b); resumed each by message after the reset, worktrees intact (B1a/B1b told to commit immediately: they had no commits).
- 2026-12-20: A-domain-rec merged (642108b); orchestrator added the conversion-id guard (taskTemplates:522). T1 on main 310/310. B1b launched. Domain complete; waiting on A-sync's report and A-migrate.
- 2026-12-20: A-domain-core merged (f978008), T1 green. B1a launched.
- 2026-12-20: M2 contract merged into main (spike core → crates/spike). A-sync must rebase over `pub mod api;` in crates/sync/src/lib.rs.
- 2026-12-20: S2-desktop merged (c20f953), T1 green on main. **M0 gate met** (IME left as a manual user check) → tag m0. No fallback needed (Crux 0.20/BoltFFI, shared replica, gpui all held).
- 2026-12-20: S3 merged (d7ad723); A-migrate launched. T2 on main green (exit 0, `verify: 2 steps passed`: flake check, android JVM + assembleDebug, swift-linux 17/17; ios-build SKIP: no SDK).
- 2026-12-20: **Resumed** (user goal: continue PLAN.md, same rules). Deadman re-armed; S2-desktop and S3 resumed; A-domain-core, A-domain-rec, A-sync relaunched fresh. A-migrate queued for the next free slot.
- 2026-12-20: **Paused at the user's request**: 5 agents stopped, deadman cancelled, emulator stopped.
- 2026-12-20: sync/store contract merged (4b4d8fd, T1 60/60); A-sync launched; A-migrate waits for a free slot (5 running: S2-desktop, S3, A-domain-core, A-domain-rec, A-sync).
- 2026-12-20 (after the limit reset): resumed S2-desktop, S3, S4. S4 merged. M1 domain contract merged (T1 56/56); A-domain-core and A-domain-rec launched.
- 2026-12-20: **Usage limit hit.** S2-mobile merged (main). R0 merged. Still running: S2-desktop (a10425486a58060a9), S3 (a13aceef236a0b8c1), S4 (a6682f2b2c47c3caa) — resume via SendMessage if stopped. M1 contract WIP on branch m1-contract-wip. Decisions taken for the contract (to record in ADR 0002 + deviations): recurrence = fork's catch-up (no look-ahead rows; upcoming = projections), fork instance-id formula, deterministic generated values/stamps (`Hlc::generated`), daily-or-coarser rules only, generated description empty (fork), checklist copy ids uuidv5; project/section delete = trash tasks + refuse templates/inbox everywhere; move dialog appends; Today+overdue and roll-overdue are new; fork keymap wins where PLAN §5 conflicts (PLAN extras kept); MemberProfile has email; server TZ `IWILLDO_TZ` default UTC.
- 2026-12-20: S2-mobile's first three commits (ffi crate, boltffi/android nix, Android Gradle skeleton) merged early as 090a9a3 so S3 can start; T1 on main 25/25 + all checks. S3 launched.
- 2026-12-20: S1 done (T1 green). S2-mobile, S2-desktop, S4 and R0 launched in worktrees.
- 2026-12-20: goal set; deadman armed; repo initialised (S1 started by the orchestrator).
