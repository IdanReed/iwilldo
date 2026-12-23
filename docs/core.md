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
| `Render` | shell | Re-read `view()`. Sent once an event has run: what a user does runs on its clock reading's answer (see `Time`). |
| `Store` | Rust (`iwilldo-ffi` worker / `iwilldo-runtime`) | Mirrors `iwilldo_store::DeviceStore` one to one: `Load → Loaded(Snapshot)`, `ApplyLocal → Applied(local_seq)`, `SyncRequest { limit } → Request(request, last outbox id)` (`DeviceStore::sync_request`), `Outbox → Outbox(entries)`, `Ack → Done`, `ApplyResponse → Responded(outcome)` (the handler supplies the export directory, normally `PlatformInfo.files_dir`), `ChangesSince → Feed(local_seq, changes, reload)`, `SetPref → Done`, `Reset → Loaded(snapshot)` (reset, then a fresh load; `Done` also works: the core then loads), `Restamp { server_now_ms } → Loaded(snapshot)` (`DeviceStore::restamp`, then a fresh load). Any failure: `Error(message)`. Operations must run in the order issued (a FIFO worker). |
| `Time` | shell | `Now → Now { epoch_ms, utc_offset_ms }` with the zone's current offset (the core derives "today" from it). Every event but `App` ones asks for it and runs on the answer, so an edit carries the time it was made; events run in the order they were sent. Answer at once: the user waits for it. `After { millis } → Elapsed` after that long. Timers are never cancelled: the core ignores stale ones by generation, so a shell may also drop timers when suspended, as long as `Foreground` follows. |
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

The core refreshes the access token when it expires within 60 s, ahead of expiry while it listens to the event stream, and after a 401 (once, then retries the request once). One refresh runs at a time and every request needing it waits for it (Authentik rotates refresh tokens). When the token endpoint refuses the refresh token, the core first reads the stored session (`Auth::Load`): another refresh token of the same user there (another desktop process rotated it, or signed in again) is adopted and used. Capture-only processes never refresh, sync or listen. Only the identity provider can end a session: a refresh refused with 400/401 does, and then the shell gets `Auth::SignOut` (only when the stored session still holds the refused token: another process's newer session is never forgotten), the replica and its unsynced changes stay, and the sync status says "Session expired · sign in again". A 401 from IWillDo's server for a token the identity provider has just refreshed is the server refusing a good session (a wrong audience or issuer in its configuration, its clock far off): the session and its refresh token are kept, the sync status says "Server refused the session · retrying" (state `Error`), the round is retried with the usual backoff, and a management call shows "The server refused the session; try again later". Once the server is fixed, every device syncs again without signing in. (This corrects ADR 0003's "401 → refresh once → retry once → signed-out state"; it is not a fork behaviour.) **Sign-out** (Settings → Sign out → confirm) is different: `Auth::SignOut` then `Store::Reset` (the replica and the outbox are wiped; preferences stay).

Release builds send tokens and data only over https; debug builds also allow http (dev-oidc, a local server) and accept `SettingsEvent::SetServer { url, issuer }`.

## Sync

Triggers: 2 s after the last local edit, `Foreground`, `ServerHint` (when its `seq` is past the space's cursor, or names a space the device doesn't hold), every 15 minutes while running (not in capture-only processes), `AppEvent::BackgroundSync` (WorkManager / BGAppRefresh), `SettingsEvent::SyncNow` / `CommandId::Sync`, and sign-in. One round runs at a time; a trigger during a round runs one more after it.

A round: a fresh `Time::Now` → a valid token → `Store::SyncRequest { limit: 500 }` (the request built from the replica file: every space with its stored cursor, the stored server and dataset ids, the oldest outbox batch — so desktop processes sharing a replica never send stale cursors) → `POST /api/v1/sync` → `Store::ApplyResponse` → the merge in memory → `Store::Ack` → again while the batch was full. Outcomes:

| Answer | What happens | `SyncVm` |
|---|---|---|
| 2xx | merged, acked | `Idle`, "Synced just now" |
| 401 | refresh, retry once; a second 401 keeps the session and retries with backoff | `Error`, "Server refused the session · retrying" |
| refresh refused (400/401 from the token endpoint) | signed out, the replica and outbox kept | `SignedOut`, "Session expired · sign in again" |
| 400 | that batch isn't retried until the next trigger | `Error`, "The server rejected a change" |
| 400 `clock_drift` (stamps more than a day ahead of the server's clock) | `Store::Restamp { server_now_ms }` re-stamps what the fast clock wrote (answers `Loaded`, installed without clearing undo), the HLC follows the server's time from then on, a toast says "This device's clock is N hours ahead", and the round retries once | `Idle` after the retry |
| any answer whose `Date` is an hour or more from this device's clock | a toast: "This device's clock is N hours behind" (or ahead), once per whole-hour skew; a slow clock needs nothing else (the HLC moves past what it observes, and local batches are checked against the newest stamp observed, not the device's clock) | — |
| 5xx, other | retry after 30 s · 2ⁿ (max 15 min) | `Error`, "Sync failed: HTTP 503" |
| transport error | retry with the same backoff | `Offline`, "Offline · 3 changes waiting" |
| new server id (a restore) | the store re-queued everything; another round sends it | — |
| new dataset id (`import-wbd`, `reset-dataset`) | the store exported the unsynced outbox to a file and replaced the replica; the core reloads it, toasts the file's path and keeps it in the status label | `Idle`, "… saved to /path" |
| a space marked `forbidden` | dropped from the store and memory, with a toast | — |

The label says what waits first: "1 change waiting · last synced 2 min ago"; with nothing waiting, "Synced 2 min ago".

`SyncVm.pending` counts the items waiting (entities with changes in the outbox, so one capture is one), as the store counts them: every `Store::Loaded` snapshot (`outbox_items`) and every local feed (`Feed`'s fourth value) carries the count, and the core reads the feed after each of its saves and acks, so processes sharing a replica agree. After the first successful round, a user with no spaces gets one named "Personal" (`POST /api/v1/spaces`).

**Desktop shared replica.** Every process of a profile opens the same `DeviceStore`. When another process writes it, send `AppEvent::ReplicaChanged`: the core asks `Store::ChangesSince { local_seq }` and merges the feed, or reloads when the feed says `reload` (a reset, a new dataset, dropped spaces, new server-owned data) or names a space the process doesn't hold. The core advances its `local_seq` only from feeds, so a write by another process can't be skipped; re-reading its own writes is harmless.

Live updates: the core sends `Platform::ListenEvents` after sign-in, after every token refresh and on foreground (not in capture-only processes); mobile shells listen only in the foreground. While it listens, the core refreshes the access token on a timer a minute before it expires (half its life for shorter tokens) and listens again with the fresh one; an expired token is refreshed before listening. A shell whose stream is refused (401/403: the server ends a stream when its token expires) sends `AppEvent::EventsRefused`; the core then refreshes and listens again if the token has expired (a stream refused with a good token waits for the timer, so a misconfigured server can't make it loop).

## Settings

Every `SettingsEvent` is handled by the core; results and errors show in `SettingsVm` (the overlay) and toasts:

- `SignIn`, `SignOut` (asks for confirmation; see below), `SetServer` (debug builds), `SyncNow`.
- Themes: `SetTheme` picks light, dark or the system's; `SetPalette` makes a theme its side's and sets the choice to that side. `ThemeVm.palette` holds the colours of the one in effect (`palette.rs`), and shells draw with those.
- Layout, handled by `ui`: `SetArrangement`, `ResetArrangements` (see Layout and preferences).
- Spaces: `SwitchSpace`, `CreateSpace` (switches to it once synced), `RenameSpace`, `DeleteSpace` (owner; confirmation), `Invite` / `CancelInvite` (owner; by Authentik username), `RemoveMember` (owner; confirmation; never the owner).
- `SetProfile { name, color }` (a colour preset — `red orange yellow green teal blue purple pink` — or `#rrggbb`; empty for none).
- Agent tokens: `CreateToken { name }` shows the token once in `SettingsVm.new_token` until `DismissToken`; `CopyToken` puts it on the clipboard (`Platform::CopyText`); `RevokeToken { agent }` (confirmation). The token list and the space's invites load when `ui` calls `data::refresh_settings` (when Settings opens).

Each management action is one `Http` call to the API in `crates/sync/src/api.rs` with the user's bearer. Errors land in `SettingsVm.error`: the server's `{"code","message"}` message, "You're offline", or a local validation message ("The name can't be empty", "Only the space's owner can do that").

Confirmations (sign-out, deleting a space, removing a member, revoking a token) appear as `DialogVm::Confirm` in `ViewModel.dialog`; answer with `DialogEvent::Confirm` or `Cancel`. Sign-out's message counts unsynced changes that would be lost.

## Widgets

`TodayWidgetVm`: "Today · Sun 20 Dec", today's tasks of the current space (todo in day order, then done, newest first) through the Yours filter, "3 overdue", and an empty text. The core sends `Widgets::Update` whenever it changes. `WidgetEvent::ToggleDone { task }` toggles the task wherever it is, also before the app's UI exists (a cold start from the widget); `WidgetEvent::Refresh` re-sends the widget.

## Undo

Per device, never synced, 100 steps each way (the fork's limit). Every committed batch is one step; undo and redo are ordinary edits with fresh stamps, so they sync. Title and description edits are undoable (deviation `undo-1`). Creations are undone by deleting, deletions by re-creating the entity — under a new id, since deletions are final — with every reference to it rewritten (`data::current_id` follows the new id). A step changed on another device since is refused with "Couldn't undo: it was changed on another device", and the next press goes to the step before. Removing a project, a section or a folder — undoing its creation, or redoing its deletion — follows the delete rules on the data as it is now, since others may have put things in it: their tasks go to the trash, nested nodes lift into its place, and a container holding a recurring template refuses ("Couldn't undo: project “Trip” has recurring templates; …"); a step refused that way stays where it is and runs once the template is gone. The recurring instances a template edit generates belong to the edit's step. Every destructive action and move shows a toast with an Undo button (`ToastVm.undo`), for 5 seconds; the button goes away as soon as another step is recorded. Shells send `CommandId::Undo`/`Redo`.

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

`Shell::commit`, `create_task` and `undo` go through the seam and act at the last reading; send an `Event` to test the time an edit carries.

The data half's tests are `crates/core/tests/data_*.rs`; their insta snapshots are in `crates/core/tests/data_snapshots/`.

## Commands, focus and view models (B1b)

The `ui` half: `crates/core/src/ui.rs` and `crates/core/src/ui/`.

### Rows

Every row a shell draws carries a `RowRef { list, item }`: the list that shows it, and what it is. Shells echo it back unchanged in `PointerEvent`s and `NavEvent::OpenDetail`, so the core knows which appearance of a task was touched. A task can appear in its section, its day, the overdue group, the stash and search results at once, and each list gives a gesture its own meaning (`d` on a day row unschedules; on a section row it trashes).

- **Placeholders** (`item: Placeholder`) end a list that has no todo rows (sections, days, the stash, checklists). They are focus and drop targets, and `o`/`i`/Enter on one adds a task to that list.
- **The sources pane's entries** are `list: Tree` rows: folders are `Folder { id }` and projects are `Project { id }`. The Inbox entry is the inbox project's row. Stash is a `Project` row with a fixed id (`uuidv5(nil, "source/stash")`). Use `SourceEntryVm.source` to know which source an entry selects. Never build this id yourself.
- **Upcoming occurrences** (`Upcoming { template, date }`) are read-only projections of recurring templates. They can be focused (the detail shows the template) but not dragged.

### Commands by row

A command acts on the selection if there is one, else on the focused row. With a selection it applies per row, as the fork does (`docs/fork/ui-commands.md` §5). `o`, `i`/Enter, `e`, `c` and `T` need a single focused row.

| Command | Section row | Day / overdue row | Stash row | Template | Other rows |
|---|---|---|---|---|---|
| `RemoveFromList` (`d`) | trash | unschedule | unstash | delete | checklist item: delete; tree project/folder: delete after a confirmation (the inbox and projects holding templates are refused with a toast); trash: purge after a confirmation |
| `Trash` (`Ctrl-Backspace`) | trash | trash | trash | — | |
| `Stash` (`S`) | stash at the top, keep the day | stash at the top, **unschedule** | — | — | done tasks: nothing |
| `PickDate` / `ScheduleToday` / `Unschedule` | yes | yes | yes, keeps the stash | — | |
| `NewBelow` / `NewAbove` (`o`/`O`) | a task in the section next to it | a task next to it in the original's section, scheduled next to it | the same, stashed next to it | a task next to it | placeholder: a task in that list (a day: inbox + scheduled; the stash: inbox + stashed); tree: a project beside it; the Stash entry: a task there; checklist item: an item next to it; never on done rows |
| `Open` (Enter) | edit the title | edit the title | edit the title | edit the title | tree project / Inbox / Stash: select the source; folder: collapse or expand; search hit: go to it; upcoming: the detail, and from there its template |
| `ConvertToTemplate` (`T`) | the repeat-rule editor (not on recurring instances) | same | same | edit its rule | |
| `MoveToProject` (`m`) | the project picker | same | same | same | tree node: "Move to…" (the top level, folders, projects) |

Focus follows the fork's rules. After `Space` on a single row, the focus moves to the next row in the same list (below, else above) whose state is the row's old state. After anything removes the focused row from its list, the focus moves to the next row below that is still shown, else above.

`Escape` clears things in this order: data's settings confirmation or an open editor or dialog (they are modal), then the selection and select mode, then a pending cut, then an overlay, then the detail pane, then the focus. `NavEvent::Back` (mobile) unwinds the confirmation, the editor, the dialog, select mode, an overlay and the detail, and never clears the focus.

Undo and redo go through `data` (one step per batch). When a step brings an entity back under a new id (undoing a deletion, redoing a creation), the rows `ui` holds — the focus, the selection, the detail, the clipboard — follow it (`data::current_id`).

The **clipboard** holds rows. `Copy` and `Cut` send `Platform::CopyText` with the titles, one per line. `Paste` drops after the focused row (edge `Bottom`); with nothing focused (mobile), it appends to the list in view: today's day on the Plan tab, else the selected source's first list. A cut moves its rows, and a copy duplicates them (`drop::paste_copies`). A cut is used up by one paste. Pasted rows become the selection, and the last one is focused. While the clipboard holds rows, `SelectionVm.actions` ends with a Paste entry (mobile select mode's toolbar).

`PointerEvent::Run { row, command }` runs a command on one row without moving the focus or touching the selection (mobile context menus, the detail's buttons); editors and dialogs it opens keep that row. `ToggleDoneFold` (`D`) folds or unfolds the done tasks of the focused row's section, as `PointerEvent::ToggleExpanded` with the section's id does.

Undoable labels (the toast text with Undo): moves, schedules, stashes, removals, trash, purge, conversions, paste, roll-overdue and tree moves have one. Text edits, done, nature and assignee changes have none (they are still undoable). A command that would change nothing, such as scheduling a task to the day it is already on, makes no batch and no toast.

### Focus geometry

`docs/layout.md` is the contract for the desktop layout; this is how the core implements it (`ui/screen.rs`). Columns run left to right, in both directions of the split and in both flows:

1. **The tree** (when the sources pane is visible and not zen): `sources.entries`.
2. **The selected source's lists**, `sources.lists`: the Inbox, the Stash, or a project's sections. They are a column each in `Across` and one column in `Down` (`layout.sources_flow`).
3. **The stash**, `sources.stash`, when it is open beside another source.
4. **The plan**, by `layout.plan_flow`.

   | | `Down` | `Across` |
   |---|---|---|
   | Today | one column, `plan.overdue` (when there is one) above the day | the overdue column, then today's |
   | Week | one column of seven days | a column per day |
   | 2 weeks | two such columns | a column per weekday, with a day per week in it |

   Month has no flow: a column per weekday, with a day per week in it.
5. **The detail's checklist** (when the detail pane is visible).

An open search or trash overlay is a column of its own and owns focus until it closes. The main focus and selection come back when it does.

Within a list, focus runs over the todo rows (or the placeholder), then upcoming occurrences, then done rows unless they are folded. `FocusDown` at the end of a list continues into the next list of the column and stops at the column's end. `FocusLeft`/`FocusRight` go to the adjacent column:

- between plan columns, to the same index in the same weekday (2 weeks `Down`) or week (2 weeks `Across` and Month), clamped;
- into the plan from the left, to the first row of today's list, or of the period's first day when today isn't shown (in Month the 1st, not the neighbouring month's days above it);
- into the plan from the checklist, to the task it belongs to when the plan's last column shows it, else as from the left;
- into the tree, to the selected entry;
- out of the tree, to the first row of the next column (its placeholder when it is empty);
- anywhere else, to the same index counted over the column's lists, clamped.

With nothing focused, the first move lands where entering the plan from the left does. Focus is `(row, pane)`, and no row is shown twice.

**Moves** (`Ctrl-hjkl`) go from the left side to the plan and around in it. They never change a task's project. Each is one drop or one unschedule, with one undo entry; the domain's drop rules apply.

- `MoveDown` drops on the next todo row with edge `Bottom`. Past the last one, it drops at the top of the next list: the next section on the left (in both flows), the next day in Week and 2 weeks `Down` (Sunday runs on to the next column's Monday), the same weekday a week later in `Across` and Month. `MoveUp` is the same in the other direction, into the end of that list.
- A selection moves as a block past the next unselected row.
- `MoveRight` from the left side **schedules**: the end of today when it is shown, else of the period's first day (in Month the 1st). The task keeps its section and the focus stays on its row. A stash row leaves the stash, and the focus goes to the next row there.
- `MoveRight` in the plan drops at the same index a week later in `Down`, and a day later in `Across` and Month, Sunday running on to the next Monday (appended when the index is past that list's end). It does nothing when that day isn't shown, so nothing in Today and in Week `Down`.
- `MoveLeft` in the plan is the same in the other direction; when the earlier day isn't shown it **unschedules** the task, and the focus goes to the next row of the day. On the left side it does nothing.
- An overdue row moves down to the top of today (in `Across`, right does the same) and left to unschedule. It doesn't move up, and today's first row doesn't move up into the overdue group.
- Templates and done tasks don't move into the plan.
- Checklist items move up and down within their checklist only.
- Tree nodes:
  - `MoveUp`/`MoveDown` reorder them among their siblings.
  - `MoveRight` nests the node into its previous sibling, at the end.
  - `MoveLeft` moves it out, right after its parent.

### Pointer gestures

- `Click`:
  - A plain click focuses the row, clears the selection and sets the range anchor.
  - `range` (Shift-click) selects from the anchor to the row, within one column.
  - `toggle` (Ctrl/Cmd-click) adds or removes the row. The first such click also keeps the previously focused row.
  - In select mode, a plain tap toggles.
  - Clicking a source entry selects its source.
- `Activate`:
  - On a task, template or occurrence, it focuses it and opens the detail pane.
  - On a checklist item, it edits its text.
  - On a placeholder, it adds there.
  - On a folder, it toggles it.
  - On a search hit, it goes to the task.
- `ToggleDone` toggles that one row (a task or a checklist item), not the selection.
- `Drop { rows, at }`: the core sorts `rows` in display order and makes one batch (one undo entry). Send the dragged row, or the whole selection if the dragged row is part of it.
  - `DropAt::Row` on a task row inserts before (`Top`) or after (`Bottom`) it.
  - On a placeholder, it drops into that list.
  - On a source entry, it moves the task to that source: Stash stashes it, and a project moves it to the project's first section.
  - `DropAt::List` targets a list's header: `Top` prepends, `Bottom` appends.
  - `DropAt::Project` targets a project in the tree.
  - Rejected drops do nothing.
- Dragging **tree nodes**:
  - `Top` on a tree row puts the node before that row.
  - `Bottom` on a folder (or on an expanded project with children) puts it first inside.
  - `Bottom` on another row puts it after that row.
  - `DropAt::Project` puts it under that project.
  - `DropAt::List { Tree }` puts it at the top level.
- `Swipe` on a task opens the **schedule sheet**: Today, Tomorrow, the rest of this week, Next Monday, Stash, Inbox, Pick date…, Move to project…. Each entry is a drop of the row there, as a drag between panes would be. So a stash row leaves the stash when it goes to a day. Entries the drop rules refuse are disabled.
- `ToggleExpanded { id }` collapses or expands a folder or a project. Given a section's id, it folds that section's done tasks (`ListVm.done_folded`). Both persist.

### Editing

`ViewModel.editing` describes the open editor: `kind`, the `row` it belongs to, the starting `text`, `multiline` (descriptions only), a `placeholder`, and the last submit's `error`. The shell keeps the typed text and answers with:

- `EditEvent::Submit`;
- `SubmitAndNext`, which chains: Enter in a checklist item, `o` on mobile;
- `Cancel`.

| Kind | Opened by | Submit |
|---|---|---|
| `Title` | `i`/Enter on a task or template | empty → `error: "Title can't be empty"`, the editor stays open |
| `NewTask` | `o`/`O`, a placeholder | empty → closes, creates nothing; `SubmitAndNext` opens the next one below the new task |
| `Description` | `e` (opens the detail pane) | any text (trailing whitespace trimmed) |
| `ChecklistItem` / `NewChecklistItem` | `i` on an item / `c`, `o` on an item | an existing item submitted empty is deleted; `SubmitAndNext` adds the next item after it |
| `TreeTitle` | `i` on a project or folder, the menu's "Rename section" | empty → error |
| `NewProject` / `NewFolder` / `NewSection` | `o` on a tree row, the action menus | empty → closes; a new project is selected |
| `Capture` | `QuickAdd` (`Ctrl-a`) | goes on to placing, or adds the task from the capture sheet; empty → stays; see Quick capture |

While an editor is open, commands are ignored except `Escape`, which cancels it.

### Dialogs

`ViewModel.dialog`:

- `Date`, from `s`. Answer with `DialogEvent::Date`; `None` clears the date. `quick` holds Today, Tomorrow, the rest of this week by name, and Next Monday, each with its short date in `detail` ("Wed 16 Dec"); `selected_label` is the chosen day's. A typed date that doesn't read (`YYYY-MM-DD`) keeps the picker open with `error` ("Not a date: …").
- `Choose` is every list dialog. Answer with `Choose { index }` (disabled entries are ignored; `highlighted` starts on the first enabled one); `Filter { text }` is sent on every keystroke where `filter` is `Some`.
  - The project picker: the inbox, then the tree's projects depth-first, minus the project every row already lives in. It filters case-insensitively on "path / title". `ChoiceVm.detail` holds the path.
  - "Move to…" for tree nodes: the top level, then every folder (icon 📁) and project except the node and its descendants.
  - The action menu: the fork's list, with enabled flags and key hints in `hint`, plus per-kind extras. The entry for `RemoveFromList` says what it does in that list: "Remove from the day", "Unstash", "Delete", "Delete forever"; so does the selection's toolbar. Templates get Edit repeat… and Convert to task. Sections in a project get New section below, Rename, Move up/down and Delete. Tree rows get Edit project…, New project / sub-project / folder and Move to…. The trash gets Restore and Delete forever.
  - Assignees: Anyone, then the members. The rows' common assignee is `checked`, and unset shows as Anyone. A member's entry carries their user id in `ChoiceVm.id` (so do the project form's `members`).
  - `ChoiceVm.command` names the command an action-menu entry runs, and `ChoiceVm.hint` its default key, so a shell with its own keymap shows its own hints and a phone can leave them out. `detail` never holds a hint.
  - The schedule sheet.
- While a list dialog is open, `FocusDown`/`FocusUp` move `highlighted` (clamped), `Open` picks and `Escape` closes. In the action menu, any other command closes the menu and runs on its rows (the fork forwards keys).
- `Rule`: the repeat-rule editor. Answer with `DialogEvent::Rule { rule }`. The core builds the RRULE, checks it (the editor's own checks, then `recurrence::validate_rule`) and either keeps the dialog open with `error` (also shown in `text`), or converts the task or updates the template. `text` shows the rule in words.
- `Project`: the project form, with its `title` and the name of no default assignee (`unassigned`). Answer with `DialogEvent::Project { form }`. It has no error field, so a refusal (such as an invalid colour) keeps the form open and shows a toast.
- `Confirm`: answer with `Confirm` or `Cancel`. `ui` uses it to purge from the trash and to delete projects, folders and sections. `data`'s settings confirmations (sign out, delete the space, remove a member, revoke a token, `data::confirm_dialog`) take the same field, over any dialog of `ui`'s, and get the answer first; Esc and Back cancel them.
- `Capture`: quick add, updated from `DialogEvent::Filter { text }` on every keystroke of the name. With a `sheet`, draw that; without, the `preview`. See Quick capture.

### Overlays

- **Search** (`/`): send `NavEvent::SearchQuery` on every keystroke. Results are ranked by the domain (the fork's ranking: todo before done) and capped at 100. When there are more, `note` says "There may be more matches…"; when there are none, "No matches.". The first hit is focused. Commands act on hits as on section rows, and `Open` (Enter) goes to the task in its project.
- **Trash** (`g t`): trashed tasks, newest first, with "Deleted 3 days ago · 27 days left" and the place they came from (`home`). The commands are `RestoreFromTrash` (`U`), `RemoveFromList` (purge, after a confirmation), focus and selection.
- **Help** (`?`): `CommandId::ALL` in eight groups, with labels and the default keys. Shells replace the hints with their own keymap.
- **Settings** (`g s`): `data`'s `SettingsVm`. Opening it loads the agent tokens and the space's invites (`data::refresh_settings`). `SettingsVm.arrangements` and the layout events are `ui`'s.

### Mobile

- Two destinations, `LayoutVm.mobile_tab`, set with `NavEvent::SetMobileTab`.
- Mobile shells ignore focus geometry: they send `Click`, `Activate`, `ToggleDone`, `Drop`, `Swipe` and `NavEvent::OpenDetail`.
- **Select mode** is `NavEvent::SelectMode { on }`. In it a tap toggles a row, and `SelectionVm.actions` lists the bulk commands for a toolbar.
- `NavEvent::Back` unwinds in this order: a task being placed (back to its name), the capture sheet's date picker, the editor, the dialog, select mode, an overlay, the detail.
- The plan is `PlanVm.days`, drawn as one list with sticky headers (`DayVm.long_label`). A drag past a header is `DropAt::List { Day }` or `DropAt::Row` in that day.

### Quick capture

`Event::Capture { text }` (`iwilldo add`, share targets) and the capture editor both parse PLAN §5's syntax with `capture::parse_capture`. The event creates the task at once, and one that arrives before the replica is loaded waits for it (`data::defer`). It doesn't touch an open editor. The editor goes on to placing on a desktop, and is the capture sheet in a `capture_only` process and on a phone. The toast reads "Added “title”".

- An error goes to `EditingVm.error` when the editor is open, and to a toast otherwise.
- The preview lists the title, where the task goes (left out when placing decides it: no `#section` is typed), its day, its nature, whether it is stashed, and the parser's warnings.
- In a `capture_only` process the view model holds only the capture editor and its sheet (no sources or plan), always open, and `Platform::CloseWindow` follows a capture once the store has saved it. Its sheet adds one task: until the store answers, `add` reads "Saving…", `can_add` is false, and neither `Submit` nor any way of closing does anything. When the save fails the sheet stays as it was, with the reason in `EditingVm.error`; the next `Submit` saves the name and the choices as they are then, as the same task. `EditEvent::Cancel` answers with `CloseWindow` too, unless a task is being saved: a shell whose user has submitted closes that way.

**The capture sheet** (`ui/capture.rs`, `docs/layout.md` §Quick add) is `DialogVm::Capture.sheet`, beside `EditingVm` for the name. It is `None` until the replica is loaded.

- `when` holds No day, Today, Tomorrow, Another day… and Stash; send an entry's `when` back as `DialogEvent::CaptureWhen`. `PickDay` opens or closes `picker`; answer that with `CaptureWhen::Day`, which closes it, or keeps it open with `error` when the date doesn't read.
- `places` holds the default, the Inbox, up to five recent places, then every project's sections, each place once. Send `CaptureWhere` for one, and `CaptureFilter` for every keystroke of the field: every word must be in the folders', the project's or the section's name, and the first match becomes the choice. Clearing the field goes back to the choice before it, unless one was made in the filtered list.
- `CaptureStep` is an arrow key. On "Another day…" it chooses the day picked last, else the day after tomorrow, and opens the picker.
- What the typed name says shows as the choices (a typed `@today +stash` checks two). A choice by hand wins over it, whatever is typed later, until the sheet closes.
- `EditEvent::Submit { text }` with the name adds the task from any field. For Enter in the picker, send the day first: while `picker.error` is set, `Submit` adds nothing. A filter that matches nothing leaves the choice as it was, but `Submit` then adds nothing either and says so in `EditingVm.error`, until the filter changes.
- `EditEvent::Cancel` closes the sheet. `Escape`, `NavEvent::Back` and `DialogEvent::Cancel` close an open picker first.
- On a phone with the Sources tab on, the default is the selected source's first list; for the Stash it is the Inbox, stashed. Recent places are what the sheet and placing used last.

**Placing** (`ui/placing.rs`, `docs/layout.md` §Quick add) is quick add's second step: `ViewModel.placing` is set, the editor and the dialog are gone, and the target is marked on `ListVm.target` or `SourceEntryVm.target`.

- Commands: the four focus commands move the target over the columns left of the plan; `Open` places the task, `ScheduleToday` places it on today as well, and `Escape` (or `NavEvent::Back`) goes back to the name. Every other command is ignored.
- `NavEvent::PlaceIn` places it in a list, on a day or on a tree entry; shells send it for a list's header and empty space, and for a day. An ordinary `Click` on a row places it in that row's list, and one on a tree entry in its first list (a folder opens or closes).
- `t` or a clicked day replaces a typed `@day`; Enter keeps it. A day chosen from the stash or a folder puts the task in the Inbox.
- `PlacingVm.destination` is empty on a folder, where Enter opens or closes it.
- `NavEvent::SetPlanShare` and `SetPaneSize` work while placing. A target that another device deletes gives way to the first list.
- The new task gets the focus, and the source it was placed from stays selected. Cancelling restores the source and the view from before.

### Layout and preferences

`LayoutVm` has `sources_visible` and `detail_visible` (both false in zen), `split`, `sources_flow`, `plan_flow`, `plan_share`, `sizes`, `zen`, `mobile_tab` and `select_mode`. `ToggleZen` is a toggle (deviation `keys-1`). Turning on the sources or the detail pane ends zen.

`ToggleStash` opens the stash beside the selected source (`SourcesVm.stash`), bringing hidden sources back, and closes it. It does nothing while the Stash is the selected source.

**The plan's modes** are Today, Week, 2 weeks and Month (`TogglePlanMode` steps through them; `PlanToday`, `PlanWeek`, `PlanTwoWeeks`, `PlanMonth` and `NavEvent::SetPlanMode` pick one). `PlanVm.days` always holds whole weeks except in Today. `PrevWeek`/`NextWeek` step a week, or a month in Month, and do nothing in Today; `ThisWeek` returns to the period holding today; `NavEvent::ShowWeek` shows the period holding a date. Changing the mode keeps the period (`ui/period.rs`), except that Today mode forgets it. `plan.overdue` is only filled in Today; `overdue_label` is filled in every mode.

**The split**: `split` is the direction (`ToggleSplit`, `NavEvent::SetSplit`) and `plan_share` the plan's share of the width or height in percent, 15 to 85. `NavEvent::SetPlanShare` sets it (send it when a drag of the divider ends), `GrowPlan`/`ShrinkPlan` change it by 5 and `ResetSplit` brings back the default. The share is kept per mode and direction.

**Arrangements**: every split with every mode keeps its own `sources_flow`, `plan_flow` and `plan_share` (`ui/state.rs`, `ARRANGEMENTS`). `RotateSources` and `RotatePlan` turn the current ones. `SettingsVm.arrangements` lists all eight, and `SettingsEvent::SetArrangement` sets one whether it is on screen or not; `ResetArrangements` forgets them and the pane sizes. In Month `plan_flow` means nothing: `ArrangementVm.plan` is `None`, and `RotatePlan` and the `plan` of a `SetArrangement` do nothing.

**Pane sizes**: `NavEvent::SetPaneSize` stores a pane's width in thousandths of the window's (clamped to 50–600), or forgets it. `LayoutVm.sizes` is `None` for a pane without one: the shell then uses `config.toml`'s width or its own.

The `ui` half persists its preferences with `data::set_pref` under a `ui.` prefix. Yours/All (`ToggleYours`) is `data`'s preference (`keys::YOURS_ONLY`), since the Today widget filters with it too, and so are the themes (`ui.palette.dark`, `ui.palette.light`).

| Key | Values |
|---|---|
| `ui.source` | `inbox`, `stash`, or `project:<id>`; anything else, or a project that is gone, reads as the Inbox |
| `ui.plan_mode` | `today`, `week`, `two_weeks` or `month`; unset: `today`, and `two_weeks` on Android and iOS |
| `ui.stash_pane` | `1` or `0` |
| `ui.split` | `side_by_side` or `stacked` |
| `ui.plan_share.<split>.<mode>` | a percentage; unset or empty: the default |
| `ui.sources_flow.<split>.<mode>`, `ui.plan_flow.<split>.<mode>` | `down` or `across`; unset or empty: the default (`docs/layout.md` §Arrangements) |
| `ui.size.<pane>` | `tree`, `section`, `stash` or `detail`, in thousandths of the window's width; unset or empty: the shell's default |
| `ui.sources_pane`, `ui.detail_pane`, `ui.zen` | `1` or `0` |
| `ui.collapsed` | collapsed tree nodes (new ones start expanded) |
| `ui.folded` | sections with folded done tasks |
| `ui.mobile_tab` | `plan` or `sources` |
| `ui.capture_places` | the sections quick add used last, the latest first |

The plan's period isn't persisted: it always starts on the one holding today.

### View models

- `ViewModel.account` is who is signed in and to which server, without opening Settings (`sync` has the state). `ViewModel.welcome` is the first screen's text, in `Phase::Welcome` only.
- A day's placeholder says "Nothing planned" only when the day shows nothing; with done tasks or upcoming occurrences its title is empty, and it stays a focus and drop target.
- Everything is pre-formatted:
  - row days: "Today", "Tomorrow", "Mon 21", "overdue 3d";
  - homes: "Home › Week" chips with the project's colour and icon;
  - checklist counts: "1/3";
  - list subtitles: "3 left";
  - plan titles: "14 – 27 Dec 2026", "December 2026", "Today, Wed 16 Dec".
- A **day column** renders `list.rows` (the todo rows, or the placeholder), then `upcoming`, then `list.done`. That is the order focus moves in.
- The **left side** renders `sources.entries`, `sources.lists`, then `sources.stash`.
- The **detail** shows the last focused task, template or occurrence while the detail pane is visible. Its `actions` include Must do, Nice to do and Clear nature (the current one disabled), and an occurrence's include "Go to template" (`Open`).
- Every screen is snapshot-tested through the real core and B1a's fake shell (`crates/core/tests/ui_fixtures.rs`, snapshots in `crates/core/tests/ui_snapshots/`) and exported to `fixtures/viewmodels/` as a whole `ViewModel`. The prefix names what the file shows:
  - `app__`: the desktop panes;
  - `dialog__`: a dialog;
  - `overlay__`: an overlay;
  - `mobile__`: the mobile destinations and select mode;
  - `capture__`: the quick-add popup.
- Regenerate the fixtures after an intended change:

  ```sh
  INSTA_UPDATE=always cargo nextest run -p iwilldo-core --test ui_fixtures viewmodel
  UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core --test ui_fixtures exported
  ```

  A stale export fails the test.

### Tests

`crates/core/src/ui/tests/` unit-tests the half through a fake host over a bare `SpaceData`: geometry, every command, editing, dialogs and gestures. `crates/core/tests/ui_flows.rs` runs it end to end through the fake shell: batches reaching `Store::ApplyLocal`, undo and redo, drops, capture before the load and in the popup, search over the replica's index, the trash, Settings and data's confirmations, Yours/All and the persisted preferences. `crates/core/tests/ui_support/` seeds the standard week.
