# IWillDo: Plan

Status: draft for sign-off, not started. Written 2026-12-20.
Behavioural reference: the Ido fork `IdanReed/Ido` @ `251ba447` (Will Be Done + OIDC + assignees), local clone at `~/local/projects/Ido`. Ido is live at `ido.svc.idanreed.com` (BBS `stacks/ido`, port 10311). **IWillDo is deployed alongside Ido under its own name and host. Your data moves over only after you've reviewed it (§9 M5).**

## 0. Goal

**IWillDo** is a rewrite of Ido as a Rust core behind native shells, for two people. Idan uses Android and the desktop; Idan's partner uses an iPhone. **Four daily-driver shells, all with full feature support:**

- a **TUI** (ratatui), dense and keyboard-first;
- a **native desktop GUI** (gpui, Zed's UI framework), the same layout with the mouse and drag-and-drop;
- **Android** (Jetpack Compose);
- **iOS** (SwiftUI).

Plus an offline-first sync server in Rust, running as a container on the homeserver, which also serves Claude Code's MCP integration. Nix for everything that can be declarative.

**Why the rewrite:** the PWA is poor on phones (dragging tasks doesn't work), there's no good keyboard-dense desktop client, and customizations are easier to build on a core we own than on an upstream fork.

**Kept from Ido:** spaces shared between members, projects in nested folders, sections, tasks, checklists, the day plan, the stash, recurring tasks (RRULE templates), nature (must / nice / unknown), assignees with project default assignees and the Yours/All view, member names and colours, trash (30 days), search, undo/redo, multi-select, the MCP server, and the REST paths that `ido-api` uses.

**Cut:** notes (items that aren't tasks); the read-only viewer role, so every member can edit; mindmaps; backgrounds, covers and the photo of the day; external calendars (CalDAV/ICS); comments; attachments and inline images; **times of day and durations** (a task is planned for a day, never a time, so the week time grid goes too); the web app and the Electron app; password accounts, email, captcha and feedback; TickTick/Todoist import; public guest links; Redis, Turso, S3 and telemetry; Yjs rich text (descriptions become plain Markdown, see §3).

**Built in from day one:** quick capture (a Today widget, Android share target and Quick Settings tile, `iwilldo add`, a desktop quick-add popup) and a configurable TUI (keymap, layout, colours, defaults in TOML, plus a home-manager module).

## 1. Decisions

| Area | Choice | Why |
|---|---|---|
| Core | **Crux `=0.20.0`** with the exact pins Idid uses: `crux_macros =0.10.1`, `facet =0.46.5`, `facet_generate =0.19.1`, `crux_http =0.20.0`, **BoltFFI `=0.29.3`** (CLI packaged in our flake). | Crux 0.20.0 is still the latest release. Idid proved this exact set on this machine (Android emulator, Swift on Linux), so `nix/boltffi.nix`, `nix/android.nix` and `nix/ios.nix` can be copied, not rediscovered. Upgrades only as their own task. |
| Domain logic | **`iwilldo-domain`**: a pure crate with no Crux dependency. Entities, placement and drop rules, order keys, recurrence, assignee rules, trash, quick-capture syntax, search, agenda and plan queries. | Every shell, the server, MCP and the importer use the same rules, so the server's MCP answers match what the apps show by construction. |
| Device storage | **SQLite via `rusqlite` (bundled), on the Rust side.** The core's `Store` effect is handled in Rust: by the FFI `EffectRouter` on mobile and by `iwilldo-runtime` on the desktop. | One storage implementation shared with the server and testable on Linux (Idid ADR 0005). |
| Desktop shells | **In-process Rust shells, no FFI.** `iwilldo-runtime` implements every effect (Store, Http via reqwest, Time, Auth, Platform) once, and the TUI, the GUI, the `iwilldo` CLI and `testkit` all run on it. | The desktop gets the full core with nothing to bridge; the test harness is the same code the TUI runs. |
| Desktop replica | **One replica per desktop profile** (`$XDG_DATA_HOME/iwilldo/<profile>/replica.db`), shared by every process (TUI, GUI, `iwilldo add`). Each process notices other processes' writes (`PRAGMA data_version`, plus inotify) and loads them into its core; a lock file makes sync single-flight. | `iwilldo add` from a hotkey must appear in an open TUI at once, offline included. Fallback, if spike S2 shows the shared file is fragile: a per-user daemon owns the replica and the frontends attach over a Unix socket. |
| TUI | **ratatui `0.30` + crossterm**, binary `iwilldo`, which also carries the CLI subcommands (`iwilldo add`, `iwilldo sync`, `iwilldo login`, `iwilldo status`). | The mainstream Rust TUI; `TestBackend` buffer snapshots make it testable in `nix flake check`. |
| Desktop GUI | **gpui `=0.3.0` + `gpui_platform =0.3.0` + gpui-component `=1.0.0`** (Apache-2.0; gpui-component pins gpui `=0.3.0` itself), binary `iwilldo-desktop` (with `--quick-add` for the hotkey popup). | Your choice: Zed's framework, GPU-rendered, keyboard-first, with a dense look. gpui has element-level drag-and-drop (`on_drag`/`drag_over`/`on_drop`, as Zed's tabs and project panel use) and keymaps/actions built in. **gpui itself has no text input, list or tree widgets**, so gpui-component supplies them, plus a Markdown view. **Tests:** gpui's `test-support` platform runs headless interaction tests (keystrokes, mouse, drags) against the real views. It renders no pixels, so screenshots come from the real binary under a headless Wayland compositor on lavapipe (spike S2 settles the setup). Fallback: egui 0.38 (built-in drag-and-drop, `egui_kittest`). |
| Shared desktop config | **`iwilldo-config`**: one TOML file (`~/.config/iwilldo/config.toml`) for keymap, layout, theme and defaults, read by the TUI and the GUI. The keymap maps keys to the core's **command set** (`Event::Command`), so both desktop shells bind the same actions. | Customization is a goal. The commands live in the core, so a remap can't change behaviour, only which key triggers it. |
| Android | Compose + Material 3, minSdk 28; **Glance** Today widget (toggling done works from the widget); a Quick Settings tile and a share target for quick capture; AppAuth; WorkManager sync. | Idid's Android infrastructure (AppAuth, Keystore, WorkManager, `Core.kt` plumbing, Roborazzi) is copied. |
| iOS | SwiftUI, iOS 17+, `ObservableObject`, SwiftPM layout built with **xtool on Linux**, installed with **SideStore** (free Apple ID). A read-only WidgetKit Today widget; a share extension if xtool can build one, otherwise when the Mac arrives. | The Idid path (its PLAN §7 and ADR 0003). Until the Xcode 27.1 SDK is installed, iOS is verified only by Swift-on-Linux tests and the thin-shell rule. |
| Sync | Offline-first, **one LWW register per field**, HLC stamps, tombstones, a per-space change log with a `seq` cursor, and a server identity that makes devices re-send everything after a restore. The model is `habits-sync` from Idid, generalised to tables and spaces. See §3. | Ido's own protocol is also per-field LWW with HLCs, so behaviour carries over. Two users and small data. |
| Live updates | **Server-sent events** (`GET /api/v1/events`): a hint naming the space and its new `seq`, so open clients sync at once. Mobile listens only while in the foreground. | Your partner's edits show up live. No push service (no FCM). |
| Server | **axum 0.8 + rusqlite**, a single binary with `healthcheck`, `import-wbd`, `rotate-server-id` and `agent` subcommands. Nix `dockerTools` image on GHCR. | Same pattern as Idid and ratio-manager. |
| MCP | Served by `iwilldo-server` at the **same path** (`https://iwilldo.svc.idanreed.com/api/mcp`, stateless Streamable HTTP, JSON responses), with the same tool names, parameters and text-outline output, minus the cut features. Moving Claude Code over at migration therefore changes only the URL and the MCP server name. **rmcp** pinned exactly; a hand-rolled JSON-RPC handler is the fallback if rmcp's stateless mode can't match the current responses. | The `ido-tasks` skill and `ido-mcp-headers` keep working. Diffed against the live fork by T4. |
| Auth | **Authentik native OIDC.** Apps are public clients using Auth Code + PKCE: a custom-scheme redirect on mobile, a loopback redirect (`http://127.0.0.1:<port>/callback`) on the desktop. The server validates JWTs against the JWKS. **Agent tokens** (opaque, stored as SHA-256) authenticate MCP and REST. | Same as Idid. Agent tokens keep Claude Code off the user's own OIDC session. |
| Rich text | **Markdown as plain text**, one LWW register per field. Rendered on display (light styling in the TUI, gpui-component's Markdown view, a Compose Markdown renderer, `AttributedString(markdown:)`) and edited as text; the TUI opens `$EDITOR` for long descriptions. | Without the web editor, Yjs only bought merging of concurrent edits to the same description, which two people rarely make. Accepted trade-off: the later edit wins. |
| License | **AGPL-3.0-or-later.** | Upstream Will Be Done is AGPL-3.0, and we port its behaviour, tests and sync rules. Idid code copied in is your own, and GPL-3.0 code may be combined with AGPL-3.0 (GPLv3 §13). |
| Name | **IWillDo** (decided 2026-12-20). Identifiers:<br>• app ID **`com.idanreed.iwilldo`**, redirect `com.idanreed.iwilldo:/oauth2redirect`;<br>• host `iwilldo.svc.idanreed.com`, port 10312, data `/mnt/fast/iwilldo`;<br>• image `ghcr.io/idanreed/iwilldo-server`;<br>• repos Forgejo `idan/iwilldo` and GitHub `IdanReed/iwilldo`, checkout `~/local/projects/iwilldo`;<br>• crates `iwilldo-*`, binaries `iwilldo` (TUI and CLI) and `iwilldo-desktop`, variables `IWILLDO_*`;<br>• Authentik application `iwilldo`, group `iwilldo-users`. | Its own name means its own host, stack and Authentik app. It runs next to Ido without touching it, and the migration never has to take over `ido.svc`. |

## 2. Architecture

```
┌────────────────────────────────── crates/ (Rust workspace) ──────────────────────────────────┐
│ domain   pure logic: Space/Folder/Project/Section/Task/Checklist/Template, placement + drop   │
│          rules, order keys, RRULE expansion, assignees, trash, quick-capture parser, search,  │
│          agenda/plan queries                                                                  │
│ sync     HLC, registers, Change, ReplicaState, LWW merge, order keys, wire types              │
│ store    rusqlite: DeviceStore (outbox, cursors, local_seq) + ServerStore (per-space logs)    │
│ core     Crux App: Event · Command set · Model · ViewModel per screen · undo · selection      │
│          Effects: Render · Store · Http · Time · Auth · Platform · Widgets                    │
│ ffi      BoltFFI bridge + EffectRouter (Store in Rust, rest → Kotlin/Swift)                  │
│ runtime  desktop effect handlers + shared-replica watcher + OIDC loopback + token file       │
│ config   TOML config: keymap → Command, layout, theme, defaults                              │
│ tui      ratatui shell, binary `iwilldo` (+ add/sync/login/status)                               │
│ desktop  gpui shell, binary `iwilldo-desktop` (+ --quick-add)                                    │
│ server   axum: /api/v1/sync, /api/v1/events (SSE), /api/mcp, REST subset, /api/health,       │
│          admin CLI, jobs (recurring generation, trash purge)                                  │
│ migrate  HyperDB (WBD SQLite) reader → IWillDo changes + legacy archive                           │
│ dev-oidc test issuer (copied from Idid)        testkit  headless multi-device sims            │
│ wbd-diff T4 runner: the old Ido server vs ours, same ops through MCP                          │
└──────┬───────────────────┬──────────────────────┬──────────────────┬──────────────────────────┘
       │ JNI (cargo-ndk)   │ C ABI (staticlib)    │ in-process       │ crate dep
  shells/android      shells/ios            tui + desktop       server → OCI image
  Compose · Glance    SwiftUI · WidgetKit   ratatui · gpui      iwilldo.svc.idanreed.com
       └──────────── HTTPS over the tailnet (Headscale) ──────────────┘
```

Repo layout:

```
flake.nix  flake.lock  Cargo.toml  rust-toolchain.toml  LICENSE (AGPL-3.0)
crates/{domain,sync,store,core,ffi,runtime,config,tui,desktop,server,migrate,dev-oidc,testkit,wbd-diff}
shells/android/  shells/ios/
nix/                      copied from Idid where it fits: rust, boltffi, android, ios, lint, verify
fixtures/viewmodels/      core ViewModel JSON snapshots → rendered by the shell screenshot tests
fixtures/wbd/             synthetic HyperDB databases made by the old server (importer goldens)
fixtures/wbd-diff/        minimised T4 cases, replayed against our server alone in T1
deploy/                   compose.yaml, Caddy snippet, Authentik blueprint drafts (copied into BBS at M5)
hm-module.nix             home-manager `programs.iwilldo` (config.toml, quick-add keybind helper)
docs/status.md            progress ledger (the orchestrator's resume point)
docs/adr/                 decisions (pins, contracts)
docs/deviations.md        every intentional divergence from the fork's behaviour, with the reason
docs/test-port.md         which fork tests were ported, and why the rest were not
```

Rules for the core:

- **The core owns all behaviour:** placement and drop rules, ordering, filtering (Yours/All), selection and focus, undo, quick-capture parsing, which items a view shows, recurring generation on the device, sync.
- **Shells render a ViewModel and perform effects.** They report gestures (a drag from A to B at index i), never decide what a drop means.
- Shells hold no business logic. That keeps four shells consistent, and it makes an unverified iOS shell an acceptable risk.

**What to copy from Idid** (`~/local/projects/uhabits-clone`; adapt, don't link): `nix/{rust,boltffi,android,ios,lint,verify}.nix`, `crates/dev-oidc`, `habits-sync` (as the base of `iwilldo-sync`), the server's JWT/JWKS and server-id code, the FFI `worker`/`EffectRouter`, `testkit`'s structure, Android's AppAuth/Keystore/WorkManager/`Core.kt` plumbing and Roborazzi setup, iOS `HabitsKit` plumbing and `ios-codegen`, and the `deploy/` drafts. Idid's ADRs 0002, 0004 and 0005 apply unless an ido ADR says otherwise.

## 3. Data and sync

**Entities** (per space, unless noted):

| Entity | Fields |
|---|---|
| Space (server) | id, name, members (user, role `owner` or `member`; both can edit, only the owner manages members and deletes the space) |
| MemberProfile (server-owned, synced) | user id, name, colour |
| AgentProfile (server-owned, synced) | agent id, owner user, name |
| Folder | title, parent folder, order |
| Project | title, icon (emoji), colour, inbox flag, parent (folder or project), default assignee, order, created_by |
| Section | project, title, order |
| Task | title, description (Markdown), state (`todo`/`done`), nature (`red`/`green`/`unknown`), **home** `(section, order key)`, **day** `Option<(date, order key)>`, **stash** `Option<order key>`, assignee (`unset`/`anyone`/user), done_at, template `Option<(template, date)>`, created_by, created_by_agent, trashed_at |
| ChecklistItem | parent (task or template), text, done, order |
| Template | title, description, RRULE + start date, home `(section, order key)`, nature, assignee, generated_until |

- **One LWW register per field.** `home`, `day` and `stash` are single composite registers, so a move (list and position together) is one atomic write and two concurrent moves can't leave a task half-moved.
- **IDs:** uuidv7 for new rows. Deterministic uuidv5 IDs where Ido uses them: each space's inbox project and section, and recurring instances (`template id + date`). Recurring instances are generated with deterministic stamps, so two replicas that generate the same instance write identical values and a real edit always wins.
- **Order keys** are fractional base-62 strings (`key_between`, `plan_move`, re-key on ties, as in Idid ADR 0004), with ties broken by id. Done tasks sort by `done_at`, as in Ido.
- **Trash:** `trashed_at` hides a task and restoring clears it. After 30 days the server writes the `deleted` tombstone, which nothing resurrects.
- **Recurrence:** RRULE strings expanded with the `rrule` crate, in a 2-week generation window, on devices and on the server (for MCP reads). The fork's `taskTemplates` tests are ported, and T4 diffs generation against the fork.
- **Never synced:** search indexes and derived counts (recomputed on every replica), undo history, per-device preferences (Yours/All, plan mode, theme, keymap).

**Protocol: `POST /api/v1/sync`**

- **Request:** `{api_version, node, spaces: [{space_id, server_id, cursor, changes}]}`.
- **Response:** each space's `{server_id, cursor, changes since cursor}`, plus the caller's space memberships and profiles.
- **The server, per space, in one transaction:** check the caller is a member (otherwise 403); merge by LWW; append the winning changes to the space log with a monotonic `seq`. The log keeps only the newest winning change per register, so a pull from 0 is exactly the state.
- **Re-sending is always safe.** A 2xx acks the device's outbox. Server identity (Idid ADR 0004 Amendment 1) covers restores: on a new `server_id` the device re-queues its full state.
- **Dataset id, a second identity next to `server_id`.** It changes only when the data is *replaced* (`import-wbd`, or `iwilldo-server reset-dataset`), never on a restore. A device that sees a new dataset id discards its local replica and pulls from 0. Re-sending would push the review-period data back into the migrated server. Unsynced local edits are exported to a file first and reported in the sync status.
- **Validation bounds** every field (lengths, dates 1900–2199, RRULE parse, order keys, HLC drift ≤ 1 day, ids). One invalid change rejects the whole request with 400.
- **Server-side writes** (MCP, REST, recurring generation, the trash purge) go through the same domain functions with the server's own node id, so devices receive them like any other change.
- **Triggers:** a 2 s debounce after local edits, foreground, the SSE hint, periodic (WorkManager / BGAppRefresh / a desktop timer), and manual.
- **Invariants**, each a property test: any interleaving of ops and syncs across N replicas converges; re-push is idempotent; merge is commutative and associative; trash and delete survive concurrent edits; a composite move is never split.

**Migration from the live Ido** (`crates/migrate`, `iwilldo-server import-wbd <db-dir> --archive <dir>`):

- It reads the fork's SQLite files directly (HyperDB stores each row as JSON in `data`): `main-main.sqlite`, `user-*.sqlite` and `space-*.sqlite`.
- **Users** map by OIDC subject (the fork keeps it in `googleSubject`), falling back to email. **Spaces, members and profiles** carry over. The owner stays owner; admin, editor and viewer all become `member`.
- **Agents and tokens carry over**, hashed, so the existing Claude Code token keeps working without a re-mint.
- **Projects, folders, sections, tasks, checklists, templates, daily entries, stash entries and trash** carry over. Times and durations are dropped.
- **Nothing is silently lost.** Cut data goes to a one-time legacy archive:
  - notes as Markdown files per project;
  - comments as Markdown per task;
  - attachment files with an index;
  - mindmaps as OPML;
  - the dropped times and durations as CSV.
- Every imported register gets one import stamp. Ido's clients retire at migration, so their clocks don't matter.
- **The import always starts a new dataset.** It replaces whatever the IWillDo server holds, including anything entered during the review (see dataset id above).
- **Tests:** a golden test runs on synthetic databases made by the old server itself (S4, committed in `fixtures/wbd/`). The dry run on a copy of the live data happens at M4, locally and never committed, after you approve pulling the copy.

## 4. Auth, network and integrations

- Caddy listens only on the tailnet, so **both phones need Tailscale on Headscale to sync**. Login works anywhere, because `auth.idanreed.com` is public. Offline-first covers the gaps.
- **Authentik:** one public PKCE application, `iwilldo`, with the redirects `com.idanreed.iwilldo:/oauth2redirect` and the loopback pattern, refresh tokens via `offline_access` (access 5 min, refresh 90 days rotated, as in Idid), bound to a group `iwilldo-users` (you and your partner). Ido's confidential `ido` client is untouched until Ido is retired.
- **Desktop login:** `iwilldo login` (or the GUI's sign-in) opens the browser on a loopback redirect. Tokens are kept in a 0600 file under `$XDG_STATE_HOME/iwilldo/`, using the Secret Service keyring when one is running.
- **Users** are created on first sign-in from `sub`, `preferred_username` and `email`. Membership is managed in every shell's settings: the owner adds a member by Authentik username, and a pending invite binds at that user's first sign-in.
- **Agent tokens** are minted from Settings (every shell) or `iwilldo-server agent create`. They are accepted only by `/api/mcp` and the REST subset.
- **The MCP contract** (`docs/mcp.md`, written in M2) keeps 16 of the fork's 19 tools: `list_projects`, `get_project`, `get_agenda`, `search`, `get_items`, `create_tasks`, `update_tasks`, `schedule_tasks`, `move_tasks`, `delete_tasks`, `create_project`, `create_folder`, `update_projects`, `update_folders`, `delete_projects`, `delete_folders`. The three comment tools and the `time`/`durationMinutes` parameters go, and outputs no longer list notes. As an additive change, `schedule_tasks` and `move_tasks` gain the REST `placement`, which makes the REST helper optional.
- **The REST subset** that today's `ido-api` helper uses keeps its paths and bodies: `GET /api/v1/spaces`, `POST /api/v1/spaces/{s}/tasks/{id}/move`, `POST /api/v1/spaces/{s}/tasks/{id}/schedule`, `GET /api/v1/spaces/{s}/daily-lists/{date}/items`, `GET /api/v1/spaces/{s}/sections/{id}/items`, and `GET /api/health`.
- **Claude Code** talks to Ido until the migration.
  - During the review you can register IWillDo as a second MCP server, `iwilldo`, with a token minted in IWillDo.
  - The migration commit in BBS switches over:
    - `nixos-de/modules/*/ido.nix` becomes `iwilldo.nix`, with the new URL and server name, and `iwilldo-api` replaces `ido-api`;
    - the `ido-tasks` skill becomes `iwilldo-tasks`, with no time or duration and the new placement parameter.
  - The imported agent token keeps working, so the sops value moves keys without being re-minted.
- **Hermetic tests** use `crates/dev-oidc`. Debug builds of every shell accept an issuer override.

## 5. Product scope and UX

**Feature × shell matrix.** Every cell is required. "Done" for a shell means its whole column works.

| Feature | TUI | GUI | Android | iOS |
|---|---|---|---|---|
| Sources: Today, Inbox, Stash, Projects tree (folders → projects → sections) | ✓ | ✓ | ✓ | ✓ |
| Plan: 2 weeks (Monday start) ⇄ Today toggle; previous/next week | ✓ | ✓ | ✓ | ✓ |
| Create, edit, complete, nature, assignee, checklists | ✓ | ✓ | ✓ | ✓ |
| Move: reorder, schedule to a day, stash, move to a section, unschedule | keys | drag + keys | drag + sheet | drag + sheet |
| Multi-select with bulk actions; copy, cut and paste | ✓ | ✓ | ✓ (select mode) | ✓ (select mode) |
| Undo/redo | `u` / `Ctrl-r` | Ctrl-Z / Ctrl-Shift-Z | snackbar + menu | snackbar + shake/menu |
| Recurring templates: create, edit the RRULE, convert task ⇄ template | ✓ | ✓ | ✓ | ✓ |
| Projects and folders: create, rename, icon, colour, nest, reorder, delete | ✓ | ✓ | ✓ | ✓ |
| Search (prefix match over titles and descriptions) | `/` | `/` + box | ✓ | ✓ |
| Yours/All, assignee chips, member colours | ✓ | ✓ | ✓ | ✓ |
| Trash: list, restore, purge | ✓ | ✓ | ✓ | ✓ |
| Settings: account, server URL, members and invites, agent tokens, spaces | ✓ | ✓ | ✓ | ✓ |
| Sync status, offline queue, live updates | ✓ | ✓ | ✓ | ✓ |
| Quick capture | `iwilldo add` | `--quick-add` popup | share target, QS tile, widget | share extension*, widget |
| Today widget | — | — | Glance, interactive | WidgetKit, read-only* |
| Configurable keymap, layout and theme | TOML | TOML | theme only | theme only |

\* iOS: interactive widgets need App Intents and a share extension may need Xcode; both wait for the Mac if xtool can't build them (§7 of Idid's PLAN).

**Layout (TUI and GUI)** (user decision, 2026-12-22; the full spec is `docs/layout.md`). Tasks move in one direction, from the left side to the right side.
- **Left: where tasks live.** Projects, Inbox and Stash. Selecting one lists its tasks, with a project's sections as headers. The stash can also be open beside another source.
- **Right: the plan.** Today, 1 week, 2 weeks or a month. Weeks run downwards: Monday top left, Sunday bottom left, and in 2 weeks the next Monday top right. Overdue tasks sit above today, with "roll overdue to today" as one action.
- **The divider** is adjustable, with a default per plan mode (narrow for Today, wider for the rest), remembered per mode.
- **The split** is side by side or stacked (sources above, plan below), for projects with many sections or tasks.
- A detail pane for the focused task (`v`) holds the description, checklist, nature, assignee, home, day, stash and recurrence.

**Keyboard (TUI and GUI).** The default keymap is the fork's shortcut set, so muscle memory carries over:
- `j`/`k` and `h`/`l` move the focus; `Ctrl-hjkl` moves the task (reorder, or to the previous/next day or column).
- `o`/`O` new below/above, `i`/Enter edit, `e` description, `c` checklist item.
- Space toggles done; `1`/`2`/`3` set nature.
- `s` picks a date, `t` schedules today, `r` unschedules, `S` stashes, `m` moves to a project, `T` converts to a template.
- `d`/`x` trash; `/` search; `\` toggles the stash; `v` the detail pane; `z` zen mode.
- `g d`/`g w`/`g 2`/`g m` show today, a week, 2 weeks or a month; `|` switches the split; `<`/`>` move the divider and `=` resets it.
- `u` undo; `?` help.

Every binding is remappable in `config.toml`. Bindings map to core commands, so the GUI and the TUI share them.

**Mobile.**
- Two destinations: **Plan** and **Sources**.
- **Plan** shows the 2 weeks as one continuous list with sticky day headers, or Today alone. Dragging a task past a header moves it to that day: a cross-day move is just a reorder in one list, which is the gesture that fails in the PWA today.
- **Sources** lists each source; long-press drag reorders inside a list.
- Between panes that aren't both on screen, a swipe or a tap opens a one-tap **schedule sheet**: Today, Tomorrow, this week's days, next Monday, Stash, Inbox, Pick date, Move to project.
- Tablets and landscape get the desktop's two panes, with drag between them.
- An undo snackbar follows every destructive action or move.

**Quick-capture syntax** (parsed by the core, so it works the same everywhere): `title @today|@tomorrow|@mon|@2026-12-24 #project[/section] !r|!g +stash`. Plain text lands in the Inbox.

**Look.** Dense and calm: no backgrounds or decorative animation, dark and light themes, nature as a small coloured marker, member colours on assignee chips. The TUI follows the terminal palette by default.

**Fork behaviour to keep exactly** (T4 checks the MCP-visible part):
- A task has at most one day, and the stash is independent of the day; scheduling never unstashes.
- An unset assignee takes the project's default assignee the first time the task is scheduled; `null` means "Anyone".
- Done tasks sort by when they were toggled.
- The inbox is created deterministically and can't be deleted; a project holding templates can't be deleted.
- Write tools are all-or-nothing with at most 100 entries; the agenda spans at most 62 days.
- Recurring instances generate over a 2-week window.

**Fork tests to port first:** the `apps/slices` and `apps/api` tests for kept features: ordering, drop rules, entry merge, templates and recurrence, assignees, trash, the search tokenizer, and MCP tool behaviour and outline formatting. `docs/test-port.md` lists every test, ported or skipped, with the reason for each skip.

## 6. Verification loop

Every tier has one entry point. An agent may only report "done" with the tier its brief names green, giving the command and the pass counts.

| Tier | Command | Speed | Contents |
|---|---|---|---|
| **T0** | `cargo nextest run -p <crate>`, `cargo clippy`, `cargo fmt --check` | seconds | The inner loop while editing. |
| **T1** | `nix flake check` (hermetic) | minutes | See below. |
| **T2** | `nix run .#verify` | ~10 min | See below. |
| **T3** | `nix run .#verify-e2e` | slow, per milestone | See below. |
| **T4** | `nix run .#wbd-diff -- --cases N` | per milestone | See below. |
| **T5** | `nix run .#ux-shots` + reviewer agent | per milestone | See below. |

- **T1, `nix flake check`:**
  - Rust tests:
    - the ported fork tests;
    - sync convergence proptests;
    - store migration tests;
    - server integration tests (in-process axum, temp SQLite, `dev-oidc`);
    - MCP and REST contract snapshots;
    - replay of `fixtures/wbd-diff/`;
    - importer goldens on `fixtures/wbd/`;
    - core ViewModel insta snapshots, exported to `fixtures/viewmodels/`;
    - TUI `TestBackend` buffer snapshots for every screen and the default keymap;
    - the multi-process shared-replica test.
  - Static checks: clippy `-D warnings`, rustfmt, nixfmt, statix, deadnix.
  - Packaging: the server image builds.
- **T2, `nix run .#verify`:**
  - T1.
  - The GUI:
    - **gpui `test-support` interaction tests** of every screen: keyboard, and drag between lists and days, asserted on core state and on element bounds.
    - **Screenshots** of every screen from the real `iwilldo-desktop` under a headless Wayland compositor on lavapipe, compared with goldens.
  - Android: Gradle JVM unit tests, **Robolectric + Roborazzi rendering `fixtures/viewmodels/*.json`**, and `assembleDebug`.
  - iOS: `swift test` on Linux for the non-UI glue, plus the xtool build (SKIP until the SDK is installed).
- **T3, `nix run .#verify-e2e`:**
  - A headless emulator runs instrumented Compose tests against the real Rust `.so`, including **real drag gestures**: reorder, cross-day through a header, the schedule sheet, select mode, the Glance widget toggle and the share target.
  - Multi-device sync e2e: emulator + TUI + GUI (both on `iwilldo-runtime`) + `testkit` clients + a local server + `dev-oidc`.
  - Offline/online flapping, midnight rollover of Today, DST, and two desktop processes on one replica.
- **T4, `nix run .#wbd-diff -- --cases N`:**
  - The **old Ido server** (the pinned fork image, run with Docker) and ours get the same randomly generated op scripts through MCP and the REST subset, and their normalised outputs are diffed.
  - The **migration round trip**: the old server's SQLite → `import-wbd` → our MCP outputs must equal the old server's.
  - Each new failing case is minimised and appended to `fixtures/wbd-diff/`, which T1 replays against our server alone, so T1 needs no Docker.
- **T5, `nix run .#ux-shots` + reviewer agent:**
  - Screenshot sets of every screen from the GUI (headless compositor), the TUI (rendered buffers) and Android (Roborazzi + emulator), reviewed against §5: the matrix, the layout, density, drag affordances, both themes.
  - You do a manual pass on your phone and desktop at each milestone.

**Fixture contract:** core insta snapshots export to `fixtures/viewmodels/`, and the Android, iOS and GUI screenshot tests render those fixtures. A ViewModel change therefore shows up as a reviewed diff in every shell.

**Rules:**
- Agents never weaken, skip or delete a test to make it pass.
- Ported fork tests change only with a `docs/deviations.md` entry.
- Screenshot goldens update only together with a viewed diff.

## 7. iOS without a Mac

Idid's PLAN §7 and ADR 0003 apply unchanged:
- xtool on Linux with the Xcode 27.1 SDK (`nix run .#ios-sdk-setup -- ~/Downloads/Xcode_27.1.xip`);
- a staticlib core;
- an unsigned `.ipa` installed with SideStore;
- Swift-on-Linux tests;
- `docs/mac-setup.md` for later.

Because iOS is a daily driver with no simulator on Linux, two extra rules apply:
- Every iOS screen renders `fixtures/viewmodels/` in a Swift-on-Linux test of its view-model mapping.
- Your partner's manual pass on the phone is part of each milestone gate from M3 on.

**The migration (M5 step 3) needs the iOS app on your partner's phone**, because Ido's web app retires after it.

## 8. Orchestration protocol

- **Orchestrator role.** The main session plans, writes contracts and agent briefs, merges, runs the gates, and owns `docs/status.md`, the ledger it resumes from after compaction or a crash. For long autonomous runs, arm `/deadman`. It doesn't write feature code beyond contracts and glue.
- **Contract first.** Each milestone starts with a contract commit from the orchestrator: domain types, Crux `Event`/`Command`/`ViewModel`/`Effect` enums, the DB schema, and the sync, MCP and REST wire types. Tracks build against the frozen contract, and only the orchestrator may change it.
- **Fan-out.** Up to 5 agents at once, each in its **own git worktree** (`isolation: "worktree"`), with **disjoint directory ownership**. A milestone can run as a Workflow script (fan out, verify, review) when the goal prompt opts into workflows.
- **Each brief states:**
  - the paths the agent owns, and the paths it must not touch;
  - the contract it builds against;
  - the exact verify command that must be green;
  - the definition of done;
  - the required report: what changed, the test evidence (command and pass counts), known gaps, and deviations.
- **Briefs with live access** (M4 dry run, M5) forbid impersonating users, touching Authentik admin, recovery keys and MFA. Agents never mint or read live tokens.
- **Merge gate:**
  1. The agent rebases on `main` and gets T2 green in its worktree.
  2. The orchestrator merges, and T2 runs on `main`.
  3. At milestone end: T3, T4, T5, and a `/code-review high` pass, followed by a fix round.
  4. Then the milestone is tagged `m<N>`.
- **Outward-facing actions need explicit approval:** pushing to Forgejo or GitHub, any change in `~/local/projects/server/BasicBastardSelfhosted`, publishing images or releases, pulling live data, and anything that triggers a Komodo deploy.
- **Commits:** conventional commits, with no AI attribution trailers. Agents commit after each logical step.

## 9. Milestones

### M0: Foundations and spikes

The orchestrator runs these 4 spikes in parallel:

- **S1, flake and workspace:**
  - Copy Idid's nix layout and pins; the toolchain with Android and iOS targets.
  - Devshells `default`, `android`, `ios`; stubs for the `verify*` apps.
  - `git init`, AGPL LICENSE, `docs/status.md`, an ADR pinning versions (Idid's plus ratatui, gpui, gpui_platform, gpui-component, rmcp, rrule).
- **S2, one core, four shells:**
  - A minimal core (a task list, the `Store` effect through rusqlite, one `Http` call).
  - Android: the APK passes an instrumented test on the emulator.
  - iOS: a Swift-on-Linux test over the FFI.
  - TUI and GUI on `iwilldo-runtime`.
  - **gpui on this desktop:**
    - it renders on niri/Wayland;
    - gpui-component's text input works, IME included;
    - a keymap binds core commands;
    - a drag between two lists reaches the core as one gesture event;
    - a `test-support` test drives a drag headlessly;
    - one screenshot is captured under a headless compositor inside a nix app.
  - **Two desktop processes on one replica:** an `iwilldo add` write appears in a running TUI within 1 s, offline.
- **S3, Android drag:**
  - Compose long-press reorder, plus a cross-day move through sticky day headers in one `LazyColumn`, with auto-scroll.
  - Instrumented gesture tests pass on the emulator.
  - The schedule sheet as a stub.
- **S4, the old-Ido harness:**
  - The pinned fork image runs under Docker from a nix app.
  - A user and an agent token are provisioned headlessly.
  - An MCP op script runs and the SQLite files are dumped.
  - A Rust HyperDB reader opens the dump; the first synthetic `fixtures/wbd/` set is committed.

**Gate:** T1 green; the emulator round-trip and drag tests pass; the gpui checks pass; the shared-replica test passes; the old server answers a scripted MCP session; the pin ADR exists.

**Fallbacks, each needing your sign-off:** Crux 0.18 + UniFFI if 0.20/BoltFFI fails; the daemon replica if the shared file fails; egui 0.38 if gpui fails a check on this desktop.

### M1: Domain, sync and storage

The orchestrator lands the contract first: entity types, registers, the `Change` wire type, the store signatures. Then three tracks run in parallel:

- **A-domain** (`crates/domain`): placement and drop rules, ordering, recurrence, assignee rules, trash, quick-capture parser, search, agenda and plan queries. The ported fork tests.
- **A-sync** (`crates/sync`, `crates/store`): registers, merge, server identity and dataset id, DeviceStore (outbox, `local_seq`, change feed) and ServerStore (per-space logs, membership). Convergence proptests (≥10k cases).
- **A-migrate** (`crates/migrate`): the HyperDB reader, entity mapping, legacy archive, goldens on `fixtures/wbd/`.

**Gate:** T1 green; every ported test passes; the proptests are green at 10k cases; the importer goldens pass.

### M2: Core, server and MCP

Four tracks in parallel:

- **B1, Crux core:**
  - Every screen's events and ViewModels (sources, plan, detail, settings, members, tokens, trash, search, templates).
  - The command set, focus and selection, undo/redo, sync orchestration, quick capture.
  - insta fixtures.
- **B2, server:** sync, SSE, auth (JWT + agent tokens), members and invites, the admin CLI (incl. `import-wbd` and `reset-dataset`), the dataset id, recurring generation, trash purge, healthcheck.
- **B3, MCP + REST + T4:** the 16 tools and the REST subset on the server; the `wbd-diff` runner; `docs/mcp.md`.
- **B4, runtime + testkit:** `iwilldo-runtime` (all desktop effects, the shared replica, OIDC loopback), `iwilldo-config`, `testkit`, `dev-oidc` (copied).

**Gate:** T1 + T2 green; 2 testkit clients and the server converge; T4 shows 0 diffs over 2k cases.

### M3: Shells

Four tracks in parallel:

- **C1, TUI:** the full matrix column, the keymap and config, `iwilldo add`/`sync`/`login`/`status`, buffer snapshots.
- **C2, desktop GUI:** the full matrix column, drag-and-drop, the quick-add popup, `test-support` suites, headless screenshots.
- **C3, Android:** the full matrix column, drag and the schedule sheet, the Glance widget, the QS tile and share target, AppAuth, WorkManager, Roborazzi.
- **C4, iOS:** the full matrix column, drag and the schedule sheet, read-only WidgetKit, a share extension if xtool allows, `ASWebAuthenticationSession`, BG refresh, the xtool build once the SDK is in.

**Gate:**
- T2 + T3 green.
- T5 review closed for TUI, GUI and Android.
- iOS compiles, or is documented as SDK-blocked.
- Your manual pass.

### M4: Hardening and migration dry run

- Multi-device sync e2e; offline flapping; midnight and DST; two desktop processes.
- Performance: 5k tasks and 2 years of day lists on a mid-range phone, plus a TUI frame budget.
- The **migration dry run** on a local copy of the live Ido data, after you approve pulling it: `import-wbd`, then T4's comparison against the live outputs; the archive is checked by hand. Nothing from it is committed.
- `/code-review high` and `/security-review` on the server: auth, membership, input limits, per-space isolation, agent tokens.

**Gate:** every tier green and every finding closed.

### M5: Deploy alongside Ido, review, then migrate

Prepared autonomously, in four steps. **Each outward action needs your approval**, and step 3 waits for your explicit go after the review. Ido stays live and untouched until step 3.

**Step 1: deploy alongside Ido.**
- **Server image:** `dockerTools`, version-tagged, pushed to GHCR by GitHub Actions (the Idid precedent). Repos: Forgejo `idan/iwilldo` + GitHub `IdanReed/iwilldo`.
- **BBS, on a branch, then pushed:**
  - `stacks/iwilldo` on `127.0.0.1:10312` at `iwilldo.svc.idanreed.com`, data in `/mnt/fast/iwilldo`.
  - The `iwilldo` Authentik blueprint with group `iwilldo-users`.
  - Caddy vhost (bearer only; the apps are the only clients).
  - `sqlite_backup` line, Gatus probe, Glance tile, `docs/services.md` row.
  - `./tests/run.sh stack iwilldo` green.
  - Nothing in `stacks/ido`, its Authentik app or the Claude Code wiring changes.
- **Clients:**
  - a signed Android APK on GitHub releases (Obtainium);
  - an `.ipa` for SideStore;
  - the desktop binaries as a flake package, plus `hm-module.nix` wired into `nixos-de`.
- **Install walkthrough:** `docs/install.md`.
- **The server starts empty.** If you want to review with your real tasks, a **trial import** of a copy of the live data is a separate approval. Edits made in IWillDo during the review are not kept: step 3 replaces them.

**Step 2: your review.**
- You use IWillDo on the TUI, the GUI and Android, and your partner uses it on the iPhone, alongside Ido.
- Findings go to `docs/review.md`. Each fix round runs the merge gate and redeploys, with each redeploy approved.
- The step ends only with your explicit go for the migration.

**Step 3: migrate** (one approved step, after your go and your partner's iOS install):
1. Take a final backup of Ido, then stop `stacks/ido` so nothing writes to it.
2. Copy its database directory to the IWillDo host and run `iwilldo-server import-wbd`. This starts a new dataset, so every device drops its review data and pulls the imported data.
3. Check the import: T4's comparison of IWillDo's MCP outputs against the stopped Ido's databases, plus the counts in the import report.
4. Switch Claude Code in BBS: `iwilldo.nix`, the `iwilldo-tasks` skill, `iwilldo-api` (§4).
5. Write the legacy archive to `/mnt/fast/iwilldo/legacy-archive/` (in the backup set).

**Step 4: retire Ido** (approved separately, after a grace period of your choosing):
- Remove `stacks/ido` from Komodo; remove `ido-oidc.yaml` with a removal-only blueprint; delete the `docs/services.md` row.
- Keep `/mnt/fast/ido` read-only for 30 days, then delete it on your approval.
- Archive the fork `IdanReed/Ido` on GitHub.

**Rollback:** until step 4, starting `stacks/ido` again restores Ido exactly as it was at step 3.

## 10. Risks

| Risk | Mitigation |
|---|---|
| Crux/BoltFFI churn | Idid's exact pins and plumbing; single-await commands (Idid ADR 0005 task discipline); Crux 0.18 + UniFFI as the fallback. |
| Four full shells is a lot of UI | The core owns behaviour and every ViewModel is a shared fixture, so each shell is rendering plus gestures. Tracks run in parallel in M3. |
| iOS can't be run on Linux, and it's a daily driver | Swift-on-Linux fixture tests, the thin-shell rule, your partner's manual pass from M3 and in the review, the migration gated on the install. |
| Shared desktop replica across processes | Spike S2 proves it; the daemon fallback. |
| gpui is young on crates.io (0.3) and moves with Zed; its tests render no pixels; it needs Vulkan | Exact pins for gpui, gpui_platform and gpui-component (they move together); spike S2 proves input, IME, drag, keymap and headless screenshots on this desktop; upgrades are their own task; egui 0.38 as the fallback. |
| MCP drift breaks Claude Code | T4 diffs every tool against the fork; you can try the `iwilldo` MCP server during the review; the skill switches in the migration commit. |
| Review-period data leaks into the migrated server | The dataset id: devices discard their replica on a new dataset instead of re-sending (§3), covered by a testkit scenario. |
| RRULE expansion differs from the fork's JS `rrule` | Ported template tests plus T4 generation diffs. |
| Concurrent edits to one description: the later one wins | Accepted (two users); documented in `docs/deviations.md`. |
| Android drag regressions | Real-gesture instrumented tests in T3 from S3 on. |
| Losing data in the migration | Legacy archive, goldens from the real old server, the M4 dry run, the check in step 3, Ido kept restartable until step 4 and its data read-only for 30 days after. |

## 11. Steps only you can do

1. **Sign off this plan** (and override any default in §12 in the goal prompt).
2. **iOS SDK:** download Xcode 27.1 (`Xcode_27.1.xip`) with any Apple ID, then `nix run .#ios-sdk-setup -- ~/Downloads/Xcode_27.1.xip`. This is the same step Idid is waiting on, and one SDK serves both apps.
3. **Your partner's iPhone:** Developer Mode, SideStore, Tailscale on Headscale (already done if Idid is installed). With a free Apple ID, IWillDo plus its widget extension take 2 of the 10 app IDs per week and 1 of the 3 active app slots.
4. **Approve:** pulling a copy of the live Ido data (the M4 dry run, and the optional trial import), and each M5 outward step.
5. **Add your partner to `iwilldo-users`** in Authentik.
6. **Review IWillDo** alongside Ido (M5 step 2), and give the go for the migration.
7. **Choose when to retire Ido** (M5 step 4).

## 12. Defaults you can override in the goal prompt

- The identifiers in the §1 Name row (repo `iwilldo`, host `iwilldo.svc`, port 10312, app ID `com.idanreed.iwilldo`).
- The server starts empty for the review; a trial import is opt-in.
- GHCR rather than the Forgejo registry.
- Migrated notes go to the legacy archive rather than becoming tasks.
- minSdk 28 / iOS 17.
- Agent concurrency ≤ 5.
- Prepare-only deploy.
