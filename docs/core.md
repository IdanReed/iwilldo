# The core (`iwilldo-core`): a guide for shell authors

The core is a Crux app (ADR 0003). It owns every behaviour; a shell renders the `ViewModel`, performs effects and reports what the user did (`Event`). This guide covers what a shell must implement and what to expect from the core. Types live in `crates/core/src/{event,effects,view_model}.rs`; the management API in `crates/sync/src/api.rs`.

Contents: [Lifecycle](#lifecycle) · [Effects](#effects) · [Auth](#auth) · [Sync](#sync) · [Settings](#settings) · [Widgets](#widgets) · [Undo](#undo) · [The data/ui seam](#the-dataui-seam) · [Testing](#testing) · [Commands, focus and view models](#commands-focus-and-view-models-b1b)

## Lifecycle

1. The shell sends `AppEvent::Start { platform }` once, as soon as it can. `PlatformInfo.process_node` must be random per process (desktop processes share a replica but mint their own ids); `files_dir` is where the core may have files written (the unsynced export on a dataset change); `debug` enables the server/issuer override; `capture_only` marks a quick-add process.
2. The core asks `Store::Load`, then `Time::Now`, then makes sure every space has its inbox and generates due recurring instances, then asks `Auth::Load`. With a stored session it syncs and opens the event stream.
3. `ViewModel::phase` is `Loading` until the replica is loaded and the clock read (and, on an empty device, until `Auth::Load` answered); `Welcome` when there is no session and no data (show sign-in; debug builds also the server and issuer fields from `SettingsVm`); `Ready` otherwise. A signed-in user whose first sync hasn't finished is `Ready` with `space: None`.
4. Events that arrive before the replica is ready are kept and handled in order once it is (`iwilldo add` may send `Capture` right after `Start`; a widget tap may wake a cold process). Shells don't need to wait.
5. `AppEvent::Foreground` when the app comes to the screen (mobile) or the window gets focus; `Background` when it leaves. On foreground the core generates due instances, syncs, re-opens the event stream and re-arms its clock tick. Mobile shells get `Platform::StopEvents` on background.
6. A database that can't be opened answers every `Store` operation with `StoreResult::Error`: the core then runs in memory only, says so in a toast and doesn't sync (it never stays `Loading`).

## Effects

| Effect | Who | Contract |
|---|---|---|
| `Render` | shell | Re-read `view()`. Sent after every event. |
| `Store` | Rust (`iwilldo-ffi` worker / `iwilldo-runtime`) | Mirrors `iwilldo_store::DeviceStore` one to one: `Load → Loaded(Snapshot)`, `ApplyLocal → Applied(local_seq)`, `SyncRequest { limit } → Request(request, last outbox id)` (`DeviceStore::sync_request`), `Outbox → Outbox(entries)`, `Ack → Done`, `ApplyResponse → Responded(outcome)` (the handler supplies the export directory, normally `PlatformInfo.files_dir`), `ChangesSince → Feed(local_seq, changes, reload)`, `SetPref → Done`, `Reset → Loaded(snapshot)` (reset, then a fresh load; `Done` also works: the core then loads). Any failure: `Error(message)`. Operations must run in the order issued (a FIFO worker). |
| `Time` | shell | `Now → Now { epoch_ms, utc_offset_ms }` with the zone's current offset (the core derives "today" from it). `After { millis } → Elapsed` after that long. Timers are never cancelled: the core ignores stale ones by generation, so a shell may also drop timers when suspended, as long as `Foreground` follows. |
| `Http` | shell | `crux_http`'s protocol. Answer every request with `HttpResult::Ok(response)` whatever the status (the core reads 4xx/5xx itself) or `HttpResult::Err(Io/Timeout/Url)` when the exchange didn't complete. A request that hangs blocks its sync round, so use a timeout (30 s is fine). |
| `Auth` | shell | See [Auth](#auth). |
| `Platform` | shell | Fire and forget. `ListenEvents { url, bearer }`: open (or re-open) `GET url` as server-sent events with `Authorization: Bearer <bearer>` (`bearer` is the bare access token) and send `AppEvent::ServerHint { space, seq }` for each `data: {"space","seq"}` event; it is re-sent after every token refresh, so replace the old stream. `StopEvents`: close it. `CopyText`, `OpenUrl`, `Haptic`, `CloseWindow` (a capture-only window may close). |
| `Widgets` | shell | `Update { today }` whenever the Today widget's view model changed (store it for the widget host). Desktop shells ignore it. |

Every request the core makes awaits one answer and continues with one internal event (Crux #577), so shells can answer in any order and at any time.

## Auth

OIDC Authorization Code + PKCE against Authentik (PLAN §4), run by the shell.

- `Auth::Load → Session { session } | None`: the stored session.
- `Auth::SignIn { issuer, client_id, redirect_uri, scopes } → Session | Cancelled | Error { message }`: run the browser flow and store the session. `redirect_uri` is `com.idanreed.iwilldo:/oauth2redirect` on mobile and empty on the desktop (the runtime picks its loopback `http://127.0.0.1:<port>/callback`). Scopes: `openid profile email offline_access`. Fill `AuthSession` from the token response and the ID token: `token_endpoint` (from discovery), `access_token`, `refresh_token`, `expires_at` (Unix ms), `subject`, `username` (`preferred_username`), `email`.
- `Auth::Store { session } → Done`: persist a refreshed session (the core refreshes tokens itself with `Http`).
- `Auth::SignOut → Done`: forget the stored session.

The core refreshes the access token when it expires within 60 s and after a 401 (once, then retries the request once). One refresh runs at a time and every request needing it waits for it (Authentik rotates refresh tokens). A refresh refused with 400/401 ends the session: the shell gets `Auth::SignOut`, the replica and its unsynced changes stay, and the sync status says "Session expired · sign in again". **Sign-out** (Settings → Sign out → confirm) is different: `Auth::SignOut` then `Store::Reset` (the replica and the outbox are wiped; preferences stay).

Release builds send tokens and data only over https; debug builds also allow http (dev-oidc, a local server) and accept `SettingsEvent::SetServer { url, issuer }`.

## Sync

Triggers: 2 s after the last local edit, `Foreground`, `ServerHint` (when its `seq` is past the space's cursor, or names a space the device doesn't hold), every 15 minutes while running (not in capture-only processes), `AppEvent::BackgroundSync` (WorkManager / BGAppRefresh), `SettingsEvent::SyncNow` / `CommandId::Sync`, and sign-in. One round runs at a time; a trigger during a round runs one more after it.

A round: a fresh `Time::Now` → a valid token → `Store::SyncRequest { limit: 500 }` (the request built from the replica file: every space with its stored cursor, the stored server and dataset ids, the oldest outbox batch — so desktop processes sharing a replica never send stale cursors) → `POST /api/v1/sync` → `Store::ApplyResponse` → the merge in memory → `Store::Ack` → again while the batch was full. Outcomes:

| Answer | What happens | `SyncVm` |
|---|---|---|
| 2xx | merged, acked | `Idle`, "Synced just now" |
| 401 | refresh, retry once; then signed out | `SignedOut`, "Session expired · sign in again" |
| 400 | that batch isn't retried until the next trigger | `Error`, "The server rejected a change" |
| 5xx, other | retry after 30 s · 2ⁿ (max 15 min) | `Error`, "Sync failed: HTTP 503" |
| transport error | retry with the same backoff | `Offline`, "Offline · 3 changes waiting" |
| new server id (a restore) | the store re-queued everything; another round sends it | — |
| new dataset id (`import-wbd`, `reset-dataset`) | the store exported the unsynced outbox to a file and replaced the replica; the core reloads it, toasts the file's path and keeps it in the status label | `Idle`, "… saved to /path" |
| a space marked `forbidden` | dropped from the store and memory, with a toast | — |

`SyncVm.pending` is the outbox length. After the first successful round, a user with no spaces gets one named "Personal" (`POST /api/v1/spaces`).

**Desktop shared replica.** Every process of a profile opens the same `DeviceStore`. When another process writes it, send `AppEvent::ReplicaChanged`: the core asks `Store::ChangesSince { local_seq }` and merges the feed, or reloads when the feed says `reload` (a reset, a new dataset, dropped spaces, new server-owned data) or names a space the process doesn't hold. The core advances its `local_seq` only from feeds, so a write by another process can't be skipped; re-reading its own writes is harmless.

Live updates: the core sends `Platform::ListenEvents` after sign-in, after every token refresh and on foreground (not in capture-only processes); mobile shells listen only in the foreground.

## Settings

Every `SettingsEvent` is handled by the core; results and errors show in `SettingsVm` (the overlay) and toasts:

- `SignIn`, `SignOut` (asks for confirmation; see below), `SetServer` (debug builds), `SetTheme`, `SyncNow`.
- Spaces: `SwitchSpace`, `CreateSpace` (switches to it once synced), `RenameSpace`, `DeleteSpace` (owner; confirmation), `Invite` / `CancelInvite` (owner; by Authentik username), `RemoveMember` (owner; confirmation; never the owner).
- `SetProfile { name, color }` (a colour preset — `red orange yellow green teal blue purple pink` — or `#rrggbb`; empty for none).
- Agent tokens: `CreateToken { name }` shows the token once in `SettingsVm.new_token` until `DismissToken`; `RevokeToken { agent }`. The token list and the space's invites load when `ui` calls `data::refresh_settings` (when Settings opens).

Each management action is one `Http` call to the API in `crates/sync/src/api.rs` with the user's bearer. Errors land in `SettingsVm.error`: the server's `{"code","message"}` message, "You're offline", or a local validation message ("The name can't be empty", "Only the space's owner can do that").

Confirmations (sign-out, deleting a space, removing a member) appear as `DialogVm::Confirm` in `ViewModel.dialog`; answer with `DialogEvent::Confirm` or `Cancel`. Sign-out's message counts unsynced changes that would be lost.

## Widgets

`TodayWidgetVm`: "Today · Sun 20 Dec", today's tasks of the current space (todo in day order, then done, newest first) through the Yours filter, "3 overdue", and an empty text. The core sends `Widgets::Update` whenever it changes. `WidgetEvent::ToggleDone { task }` toggles the task wherever it is, also before the app's UI exists (a cold start from the widget); `WidgetEvent::Refresh` re-sends the widget.

## Undo

Per device, never synced, 100 steps each way (the fork's limit). Every committed batch is one step; undo and redo are ordinary edits with fresh stamps, so they sync. Title and description edits are undoable (deviation `undo-1`). Creations are undone by deleting, deletions by re-creating the entity — under a new id, since deletions are final — with every reference to it rewritten (`data::current_id` follows the new id). A step changed on another device since is refused with "Couldn't undo: it was changed on another device", and the next press goes to the step before. The recurring instances a template edit generates belong to the edit's step. Every destructive action and move shows a toast with an Undo button (`ToastVm.undo`), for 5 seconds; the button goes away as soon as another step is recorded. Shells send `CommandId::Undo`/`Redo`.

## The data/ui seam

The core is two halves (ADR 0003): `crate::data` (lifecycle, the replica, undo, generation, auth, sync, settings, widgets, toasts) and `crate::ui` (navigation, commands, editing, dialogs, drops and the whole view model). `ui` changes data only through `data`:

- **Writes:** `data::commit(model, label, op)` runs a domain operation on the current space with a fresh `Ctx` (ids, `now`, `today`, the actor) and commits its writes as one undoable batch; `label` is the toast (with Undo), `None` for none. On `Err` nothing changes and the error is toasted. `commit_in` does the same in another space; `undo`, `redo`; `toast(model, text)`; `toast_with_undo` for flows that commit several batches.
- **Reads:** `space`, `space_id`, `today`, `now_ms`, `utc_offset_ms`, `local_date(model, ms)`, `actor`, `me`, `yours_only`, `platform` (`capture_only`, `kind`, `debug`), `search(model, query, limit)` / `search_index` (the replica's index, updated with every batch), `member_chip(model, user)`, `current_id(model, id)`.
- **View-model parts:** `phase`, `theme_vm`, `space_vm`, `sync_vm`, `settings_vm`, `toast_vm`, `widget_vm`, `confirm_dialog` (show it over any dialog of `ui`'s; answer with `answer_confirm(model, confirmed)`).
- **Lifecycle:** `is_ready`; `defer(model, event)` keeps a `ui` event that arrived before the replica (`Capture` from `iwilldo add`) until it is ready.
- **Preferences:** `pref(model, key)` / `set_pref(model, key, value)`, persisted with `Store::SetPref` after the update. `data::keys` lists the keys the data half reads (`space`, `yours_only`, `theme`, `server_url`, `issuer`, `me`, `last_sync_ms`); `ui` keeps its own under a `ui.` prefix.
- **Internal events:** `lib.rs` routes every `Event::Internal` to `data::update`, which hands `Internal::Ui` ones to `ui::update`.

## Testing

`iwilldo_core::data::testing` (feature `testing`; this crate's integration tests enable it through a dev-dependency on itself) is a fake shell:

- `Shell::new()` (desktop, noon UTC on Sunday 2026-12-20, signed out) with builders `with_local_space`, `with_shared_space`, `with_space`, `with_changes`, `with_pref`, `with_kind`, `signed_in`; then `start()` or `launch()` (`Start` + `Foreground`).
- `send`, `send_together`, `view`, `commit(label, op)`, `create_task`, `undo`, `redo`; `fire_timers`, `fire_timers_of(ms)`, `timer_millis`; `resolve_http`, `serve(&mut FakeServer)`, `lose_http`; `park_store`/`resolve_store`, `park_auth`/`resolve_auth`; logs of every Store, Auth, Platform, Widgets and HTTP request.
- `FakeStore`: `DeviceStore`'s rules in memory (outbox ids never reused, the dataset and server-id checks, forbidden spaces, the local feed and its reload marker, exports).
- `FakeServer`: `/api/v1/sync` with per-space logs, memberships and the server's identity rules, the management API and the token endpoint; tokens map to the fixture users (`access-1` → `me_id()`, `partner-1` → `partner_id()`).

The data half's tests are `crates/core/tests/data_*.rs`; their insta snapshots are in `crates/core/tests/data_snapshots/`.

## Commands, focus and view models (B1b)

The `ui` half's guide (the command set by row, focus geometry and moves, pointer drops, editing, dialogs, search, trash and help, mobile select mode and the schedule sheet, quick capture, and the view-model fixtures in `fixtures/viewmodels/`) is `docs/core-ui.md`, to be folded in here.
