# ADR 0003: Core, shells and server contract (M2)

Status: accepted (2026-12-20). Builds on ADR 0001 (pins), ADR 0002 (domain/sync/store), the fork survey (`docs/fork/ui-commands.md`, `ordering-and-moves.md`) and Idid's ADR 0005 (core architecture), whose patterns apply unless stated here. Types: `crates/core/src/{event,view_model,effects}.rs`, `crates/sync/src/api.rs`.

## Crates

| Crate | Depends on | Role |
|---|---|---|
| `iwilldo-core` | domain, sync, crux | The Crux app. No I/O, SQLite, clock or randomness. |
| `iwilldo-ffi` | core, store, boltffi | Mobile bridge: `EffectRouter`, the Store worker on `DeviceStore`, codegen. |
| `iwilldo-runtime` | core, store, config | Desktop: performs every effect in process (Store, Http via reqwest, Time, Auth with a loopback redirect, Platform incl. SSE, Widgets no-op); the shared-replica watcher. |
| `iwilldo-config` | core | `config.toml`: keymap (key or key sequence → `CommandId`), layout, theme, defaults. |
| `iwilldo-server` | domain, sync, store | axum: `/api/v1/sync`, `/api/v1/events`, the management API, `/api/mcp`, the REST subset, `/api/health`; admin CLI; jobs. |
| `iwilldo-spike-core` (`crates/spike`) | crux | The M0 spike core, kept only until its consumers (spike screens) are replaced in M3; then deleted. |

## Effects

| Effect | Handled by | Operations |
|---|---|---|
| `Render` | shell | — |
| `Store` | **Rust** (ffi worker / runtime) | `Load`, `ApplyLocal`, `Outbox`, `SyncRequest` (built from the file: use it for sync rounds), `Ack`, `ApplyResponse`, `ChangesSince`, `SetPref`, `Reset` (mirrors `DeviceStore`) |
| `Http` | shell / runtime | sync, token refresh, the management API |
| `Time` | shell / runtime | `Now {epoch_ms, utc_offset_ms}`, `After {millis}` (generation counters, never cancelled) |
| `Auth` | shell / runtime | `Load`, `SignIn`, `Store`, `SignOut` (OIDC Auth Code + PKCE) |
| `Platform` | shell / runtime | fire-and-forget: `OpenUrl`, `CopyText`, `Haptic`, `ListenEvents {url, bearer}` / `StopEvents` (SSE → `AppEvent::ServerHint`), `CloseWindow` |
| `Widgets` | shell | `Update {today}` |

Task discipline: every task awaits one request and sends one event (Crux #577).

## Model (B1 designs the fields)

Lifecycle phase; platform info; clock (now, local today, midnight timer generation); account (session, refresh in flight); replica per space (`SpaceReplica` + materialised `SpaceData` + `SearchIndex`), HLC clock, cursors, server/dataset ids, outbox length, `local_seq`; server-owned data (memberships, profiles, agents); prefs (current space, Yours/All, plan mode, theme, zen, panes, expanded tree nodes, server URL/issuer in debug); navigation (source, plan anchor Monday, mobile tab, overlay, detail row); focus, selection with anchor, select mode, editing, dialog; clipboard (copy/cut, rows); undo/redo stacks; sync state (round tag, backoff, errors); toast counter.

## Behaviour

**Start.** `Start` → `Store::Load` → `Time::Now` → ensure the inbox exists in every space (idempotent deterministic writes) → generate due recurring instances (stamped `Hlc::generated`) → render; then `Auth::Load` → if signed in, sync. Before a session exists and the replica is empty the phase is `Welcome` (sign in; debug builds can set the server and issuer). After the first sync, a user with no spaces gets one (`POST /api/v1/spaces`, name "Personal").

**A local edit** is one batch: domain operation → writes → one HLC tick → changes → applied to the replica, `SpaceData` and search index → `Store::ApplyLocal` → an undo entry → the 2 s sync debounce. Invalid local changes (`Change::validate`) are never queued.

**Undo/redo** (per device, never synced; 100 steps): an entry holds the inverse writes (`SpaceData::value` before the batch) and the redo writes; undo and redo apply them as new local edits (fresh stamps), so they sync like any edit. Undoing a creation removes the entity; redo re-creates it (under a new id if its tombstone is final; later entries are remapped). Title and description edits are undoable (deviation `undo-1`: the fork's undo ignores text). Every destructive action and move shows a toast with Undo.

**Recurring generation on the device**: after load, at each local midnight (`Time::After`), on foreground, and after a sync that changed templates; per ADR 0002.

**Sync** (Idid ADR 0005's flow, per space): triggers are the 2 s debounce, foreground, `ServerHint`, every 15 min while running (desktop timer; mobile `BackgroundSync` from WorkManager/BGAppRefresh), `SettingsEvent::SyncNow`/`CommandId::Sync`, and sign-in. Token refresh 60 s before expiry; 401 → refresh once → retry once → signed-out state; 400 → error, that batch not retried; transport/5xx → offline, backoff 30 s·2ⁿ up to 15 min. Responses: `Store::ApplyResponse` → merge into memory → apply server-owned data → `Ack`. A dataset change discards the in-memory replica and reloads, with a toast naming the export file; a forbidden space is dropped with a toast. `ListenEvents` is (re)issued after sign-in and every token refresh, and the core syncs on each hint for a space it holds whose `seq` is past its cursor.

**Desktop shared replica**: `ReplicaChanged` → `Store::ChangesSince(local_seq)` → merge (or reload when `reload`). Each process has its own `process_node` for minting ids; the replica's node id is the install's.

**Commands by row** (the fork's semantics, `docs/fork/ui-commands.md` §4–5; a multi-selection applies per row as the fork does):

| Command | Section row | Day / overdue row | Stash row | Template | Other |
|---|---|---|---|---|---|
| `RemoveFromList` | trash | unschedule | unstash | delete template | checklist item: delete; tree: delete project/folder (refusals per `del-1`); trash: purge (confirm) |
| `Trash` | trash | trash | trash | — | — |
| `Stash` | stash, keep day | stash, **unschedule** | — | — | done tasks: no-op |
| `PickDate` / `ScheduleToday` / `Unschedule` | yes | yes | yes (keeps stash) | — | |
| `NewBelow` / `NewAbove` | new task in the section | new task in the original's section, scheduled next to it | new task in the original's section, stashed next to it | new task next to it | on a list placeholder: new task in that list (a day: inbox + scheduled; stash: inbox + stashed); never on done rows |
| `Open` | edit title | edit title | edit title | edit title | tree project: select source; folder: toggle expanded; search hit: go to it |

`MoveToProject` → the project picker → `move_to_project` (append, `move-1`). `ConvertToTemplate` → the rule editor (refused on instances). `Assign` → Anyone + members. `RollOverdue` → `roll_overdue`. `ToggleStash` selects the Stash source, or returns to the previous one. `ToggleZen` hides the sources and detail panes (a toggle, `keys-1`). `Escape`: selection → pending cut → editor/dialog/overlay → detail → focus.

**Focus geometry** (keyboard shells; mobile ignores it): columns are the sources pane's lists (stacked: down from the last row of a list continues in the next list), the plan's day columns (two week rows of seven, stacked by weekday: down from week 1's Monday continues in week 2's Monday; Today mode: one column), and the detail's checklist. `FocusLeft`/`Right` move to the adjacent column at the same index (clamped; an empty column's placeholder). `Move*` (Ctrl-hjkl) is a drop computed on the same geometry: `MoveDown` = drop on the next row with edge `Bottom`, or into the next stacked list at its top; `MoveRight` = drop on the row at the same index in the next column with edge `Top`, or append when the index is past its end. The domain's drop rules decide the result.

**Pointer drops**: `PointerEvent::Drop {rows, at}` → `DropSource`s from each row's list and item → `drop::drop`. The dragged row and the rest of the selection move together, in display order. One undo entry per drop.

**Mobile**: two destinations (`MobileTab`); the plan as one list of `DayVm`s with sticky headers (a drop past a header is a `Drop` into that day); select mode toggles selection on tap; `Swipe` opens the schedule sheet (`DialogVm::Choose`: Today, Tomorrow, the rest of this week, Next Monday, Stash, Inbox, Pick date…, Move to project…); tablets and landscape use the desktop panes.

**Quick capture**: `Event::Capture {text}` (or the `Capture` editor, with a live preview dialog) → `parse_capture` → `create_task`. In `capture_only` platforms the core shows only the capture editor and sends `CloseWindow` after a successful capture.

**Widgets**: after every render whose `TodayWidgetVm` changed, `Widgets::Update`. `WidgetEvent::ToggleDone` works before the UI is shown (queued until loaded).

**Settings**: account (sign in/out), server and issuer (debug), the current space (rename, members, invites, remove, delete — owner only), spaces (switch, create), the profile (name, colour), agent tokens (list, create — shown once, revoke), theme. Each management call is one `Http` request to the API in `crates/sync/src/api.rs`; errors land in `SettingsVm::error`.

**View models**: every screen and dialog is snapshot-tested with insta and exported to `fixtures/viewmodels/<screen>__<case>.json` (stale exports fail the test; `UPDATE_VIEWMODEL_FIXTURES=1` rewrites them). The GUI, Android and iOS screenshot tests render those files.

## Server (B2, B3)

- `/api/v1/sync`, `/api/v1/events` (SSE hints for the caller's spaces), and the management API (`crates/sync/src/api.rs`) take the user's OIDC bearer, validated against the issuer's JWKS (Idid's code: `azp` and scope checks, ID tokens refused). Users are upserted from `sub`, `preferred_username`, `email` on every request.
- `/api/mcp` and the REST subset take an agent token (SHA-256 lookup) or a user bearer. MCP keeps the fork's 16 kept tools, names, parameters and text outlines (`docs/mcp.md`, written by B3 from `docs/fork/mcp.md`), minus the cut features, plus `placement` on `schedule_tasks`/`move_tasks`; `time`/`durationMinutes` are accepted and ignored (zod's strip behaviour) so old prompts keep working. `serverInfo` is `iwilldo`.
- Before an MCP or REST read of a space the server runs recurring generation (at most once a minute per space) in `IWILLDO_TZ`; a job purges the trash (30 days) every 15 minutes. Both write through the domain with the server's node id.
- Admin CLI: `serve`, `healthcheck`, `import-wbd <dir> --archive <dir> [--tz]`, `reset-dataset`, `rotate-server-id`, `agent create|list|revoke`.

## Consequences

- Shells implement Render, Http, Time, Auth, Platform and Widgets; the desktop runtime implements all of them for both Rust shells, so the TUI and the GUI differ only in rendering and input.
- A new command is a `CommandId` variant (appended, so generated enums stay stable), a default key, a help entry, and core behaviour; every shell gets it through the keymap or the action menu.
