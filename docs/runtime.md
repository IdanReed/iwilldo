# The desktop runtime, config and testkit

`iwilldo-runtime` runs the core (`iwilldo-core`) in process for every desktop program: the TUI and CLI (`iwilldo`), the GUI (`iwilldo-desktop`) and testkit's devices. It performs every effect the core asks for, so the two Rust shells differ only in drawing and input (ADR 0003 §Consequences). `iwilldo-config` is the shared `config.toml`. `iwilldo-testkit` runs devices against the real server. The core's side of every contract below is in `docs/core.md`.

## Running a process

```rust
let profile = Profile::resolve(replica_flag, profile_flag)?;        // paths
let runtime = Runtime::start(Options::new(profile, PlatformKind::Tui), shell)?;
runtime.start_core();                                               // AppEvent::Start
runtime.send(Event::App(AppEvent::Foreground));
runtime.send(Event::Command { command });                           // from the keymap
```

- `shell` implements `Shell`: `render(ViewModel)` is called on the core thread after every update that asked to render (bursts are drained first, then rendered once). `platform(&PlatformOperation) -> bool` sees every `Platform` request first; returning true means the shell performed it (the GUI could use its own clipboard; `iwilldo add` takes `CloseWindow` as "saved"). A closure `FnMut(ViewModel)` is a `Shell`.
- `Options`: the profile, the platform kind, `capture_only` (`iwilldo add`, the quick-add popup), `debug` (debug builds, or `IWILLDO_DEBUG=1`: the core then accepts `SettingsEvent::SetServer`), the `AuthOptions` (session storage and browser), the `Clock`, `Timers::Real | Manual`, and `watch` (the shared-replica watcher).
- `flush()` blocks until every request made so far, and everything it led to, has been answered (timers excepted); `flush_store()` only waits for `Store` requests (what a process must do before it exits); `when_idle(f)` calls `f` on the core thread at that point; `view()` returns the current view model.
- `InlineRuntime` runs the same core and handlers on the calling thread, for gpui's `test-support` tests (gpui's test scheduler rejects wakes from other threads). It performs `Store`, `Time::Now`, and `Auth` `Load`/`Store`/`SignOut` at once, and holds `Http`, `SignIn` and timers for the test to answer or fire.

**Threads.** The core thread owns `crux_core::Core`. The store worker owns the SQLite connection and runs `Store` requests strictly in the order issued (the core relies on it). HTTP, sign-in and the event stream run on a two-thread tokio runtime the `Runtime` owns; timers on a timer thread. Every answer comes back over the core thread's channel, so the core only ever runs there. Dropping the `Runtime` lets queued writes finish before the threads stop.

## Paths (`Profile`)

| | Default | With `--replica PATH` |
|---|---|---|
| replica | `$XDG_DATA_HOME/iwilldo/<profile>/replica.db` (`~/.local/share`) | `PATH` |
| session file | `$XDG_STATE_HOME/iwilldo/<profile>/session.json` (`~/.local/state`) | `PATH.session.json` |
| `files_dir` (exports) | the replica's directory | the replica's directory |
| `sync.lock` | the replica's directory | the replica's directory |
| `session.lock` | the session file's directory | the replica's directory |

The profile is `--profile`, else `IWILLDO_PROFILE`, else `default`; a name that could escape the directory is refused.

## Effects

| Effect | Handler | Notes |
|---|---|---|
| `Render` | `Shell::render` | |
| `Store` | `store::StoreHandler` on `iwilldo_store::DeviceStore` | One-to-one with `DeviceStore` (ADR 0002): `Load → Loaded`, `ApplyLocal → Applied`, `Outbox`, `SyncRequest → Request`, `Ack → Done`, `ApplyResponse → Responded` (exports go to `files_dir`), `ChangesSince → Feed`, `SetPref → Done`, `Reset → Loaded` (reset, then a fresh load). Any failure answers `Error(message)`. A replica that can't be opened answers every request with an error, so the core runs in memory and says so (`Runtime::replica_error` has the reason). |
| `Http` | `http` (reqwest, rustls) | Every completed exchange answers `Ok`, whatever the status (the core reads 4xx/5xx); a transport failure answers `Err(Io/Url/Timeout)`. Requests time out after 30 s (10 s to connect): the core has no timeout of its own. A sync round holds `sync.lock` from building its request to its ack (below); a token refresh goes through the shared session (Login). |
| `Time` | `time` | `Now` = the `Clock`'s `(epoch_ms, utc_offset_ms)`: the system clock and the local zone's current offset (`TZ`, else `/etc/localtime`), or a `ManualClock` tests set. `After` fires on the timer thread, or is held (`Timers::Manual`) until `Runtime::fire_timers`. The core never cancels timers; stale ones are ignored by generation. |
| `Auth` | `auth` + `session` | See Login. |
| `Platform` | the shell, then `platform` / `sse` | `OpenUrl`: `xdg-open`. `CopyText`: `wl-copy` on Wayland, else `xclip` or `xsel` (they keep serving the selection after a short-lived process exits). `ListenEvents { url, bearer }`: the SSE client (replaces any open stream). `StopEvents`: closes it. `Haptic`: nothing. `CloseWindow`: only the shell can. |
| `Widgets` | ignored | No desktop widget. |

The wrapped binaries (`nix/desktop.nix`) put `xdg-utils`, `wl-clipboard`, `xclip`, `xsel` and `libsecret` (`secret-tool`) on `PATH`, after the user's own.

### The event stream (`sse`)

`GET <url>` with `Authorization: Bearer <token>` and `Accept: text/event-stream`; each `data:` line is an `EventHint {space, seq}` JSON, sent to the core as `AppEvent::ServerHint`. Comments (the server's keep-alives) and other fields are ignored. A dropped or silent (90 s) connection reconnects with backoff (1 s doubling to 60 s; reset once a connection delivers). A 401 or 403 ends the stream and is reported to the core as `AppEvent::EventsRefused` (the server ends a stream when its token expires, and the reconnection still carries that token): the core refreshes the token and re-issues `ListenEvents`. It also refreshes ahead of expiry on a timer while it listens, so the stream rarely gets that far (review M2 #2).

## The shared replica

Every process of a profile opens the same `replica.db` (PLAN §1 "Desktop replica"): a TUI, a GUI and `iwilldo add` from a hotkey at once, offline included.

- **Noticing other processes' writes.** `notify` (inotify) watches the replica's directory. Any non-read event on `replica.db*` makes the store worker read the replica's `local_seq`; when it moved, the core gets `AppEvent::ReplicaChanged`, reads `Store::ChangesSince` from its own `local_seq` and merges the feed (or reloads when the feed says `reload`). Because a commit publishes the WAL index through shared memory, which inotify can't see, each event also schedules re-checks at +25, +150 and +600 ms. A 5 s poll covers a watcher that failed to start (`Runtime::watcher_degraded` says so).
- **Our own writes come back too.** `local_seq` moves for every write by any process; the core advances its own `local_seq` only from feeds, so it re-reads its own changes once (a no-op merge) and can never skip another process's. (The M0 spike's "load racing our own write" guard is gone: the real core merges per register instead of replacing rows.)
- **Single-flight sync** (review M2 #8). A round takes `sync.lock` (`flock`, released by the kernel if a process dies; after 60 s it goes ahead without, as the protocol is safe without it, only wasteful) before its `Store::SyncRequest` runs, and holds it through the POST, applying the response and the `Ack`; a POST that fails releases it at once (the core applies nothing), and so does the core going idle (a round dropped as stale, a reload). The request is built from the file once the lock is held, so a second process's round sends the cursors and the outbox the first one's round left: no batch is pushed twice and nothing is pulled twice. While a round waits for the lock, the process's other store operations go on (only the request waits).
- **Ids.** All processes share the replica's HLC node; each process gets a random `process_node` for the ids it mints (`PlatformInfo`).
- Numbers (`crates/tui/tests/shared_replica.rs`, debug build): `iwilldo add` spawn → a running runtime's view: worst 17 ms over 20 runs; 5 rounds of 30 captures in A while 6 `iwilldo add` run: converged 9 ms after the last exit, 180 tasks, none lost; `iwilldo add` → drawn by the real TUI in a pty: worst 20 ms.

## Login (PLAN §4)

`Auth::SignIn { issuer, client_id, scopes }` runs OIDC Authorization Code + PKCE (`S256`, `state`, `nonce`) on a loopback redirect:

1. discovery at `<issuer>/.well-known/openid-configuration` (its `issuer` must match);
2. a listener on `127.0.0.1:<free port>`, redirect `http://127.0.0.1:<port>/callback` (allowed by the Authentik app's regex redirect and by dev-oidc);
3. the browser opens the authorization URL: `Browser::System` (`xdg-open`), `Browser::Custom(opener)`, or `Browser::Headless { login_hint }`, where the runtime requests the URL itself and follows the issuer's redirect to its own listener (dev-oidc signs a hinted user in without a page);
4. the callback page tells the user they can close the tab; stale tabs (wrong `state`) and stray requests get an error page and the wait goes on; `error=access_denied` answers `Cancelled`; no answer in 5 minutes is an error;
5. the code is exchanged with the verifier, the ID token's `nonce` checked, and the session built: `token_endpoint` from discovery, the tokens, `expires_at` = now + `expires_in`, `subject`/`username`/`email` from the ID token's `sub`, `preferred_username`, `email`.

The session is stored before `SignIn` answers. `Load`, `Store` (a refreshed session; the core refreshes tokens itself with `Http`) and `SignOut` read, replace and forget it.

**One session per profile, shared by its processes** (review M2 #1). Authentik rotates refresh tokens, so two processes refreshing their own copies would present a revoked token and sign each other out. The runtime therefore routes the core's refresh POST (a form with `grant_type=refresh_token`) through `AuthHandler::refresh`, under `session.lock` (`flock`, next to the session file; at most 60 s of waiting):

1. it reads the stored session again (after waiting for the lock, if it did);
2. if that holds another refresh token (another process rotated the one presented), it answers with that process's access token when it is still good for a minute, without asking the issuer; otherwise it refreshes with the stored refresh token;
3. it stores the new session before releasing the lock, and its answer always names the refresh token in use, so the core keeps it;
4. a refresh token the issuer refuses is forgotten only if the stored session still holds it (compare and delete, under the lock).

`Auth::Store` also takes the lock and never replaces a newer session of the same user (a later `expires_at`, another refresh token) with an older one. The core, for its part, reads the stored session after a refusal and adopts another refresh token of the same user, and re-reads it on foreground after an expiry (another process may have signed in again). **Capture-only processes** (`iwilldo add`, `--quick-add`) never sync, listen, poll or refresh: they write the replica and exit, and the running app (or the next start) syncs the capture.

**Where the session lives** (`session::SessionStorage`): `Auto` keeps it in the Secret Service through `secret-tool` (attributes `application=iwilldo profile=<profile>`) when a session bus is present and the keyring answers, and removes any file copy; otherwise in the 0600 file (directory 0700, written atomically). `File` and `Memory` (tests, testkit) are the other choices. No D-Bus stack is linked.

## Config (`iwilldo-config`)

`~/.config/iwilldo/config.toml` (`$XDG_CONFIG_HOME`, or `--config`), read by both shells:

```toml
[keymap]
q = "toggle_done"      # a command by its serde name, on top of the defaults
space = "none"         # unbind a default
"g i" = "open_trash"   # a key sequence (chords separated by spaces)

[layout]
sources_width = 28     # percent of the window, 10–60
detail_width = 32
plan = "week"          # today, week, two_weeks, month; unset: as last left
split = "stacked"      # side_by_side, stacked; unset: as last left

[theme]
accent = "blue"        # "default", a terminal colour name, or "#rrggbb"
muted = "grey"
danger = "red"
must = "#d14d41"       # the red nature marker
nice = "green"
```

- **Keys.** The defaults are `CommandId::default_keys` for every command. Keys are `modifier-…-key` with `ctrl`, `alt`, `shift`, `super`, one canonical spelling each (`"Ctrl-N"` → `ctrl-n`; a lone capital is shift: `"O"` → `shift-o`; shifted punctuation is the character: `"?"`). Sequences have up to four chords. A bound key that starts longer sequences makes them untypable: they are dropped and reported (`Issue::Shadowed`), so `g = "help"` costs every `g …` sequence.
- **Shells.** The TUI feeds every key through a `Sequencer` (`g` → pending, then `t` → `OpenTrash`; a key that doesn't continue a sequence is tried on its own). The GUI binds each sequence as a gpui `KeyBinding` (gpui supports sequences natively) to `RunCommand { command }` in the panes' key context, so typing in the text line never fires a command.
- **Help.** `Keymap::help()` lists every command with its serde name, its keys in this keymap and a one-sentence doc (`iwilldo keys` prints it); `Keymap::hint(command)` ("j / Down") and `fill_hints(&mut [ActionVm])` replace the core's default-key hints in menus and the help overlay.
- **Problems.** Everything wrong is an `Issue` and the rest still applies: TOML syntax, an unreadable file, unknown settings, a non-table section, a bad key or modifier, an over-long sequence, an unknown command, a non-string value, two spellings of one key, a shadowed sequence, an out-of-range width, a bad colour. Both shells show the issues (TUI notice lines, GUI notice area).

## The shells (M2 minimal)

Both render the core's view model and nothing else; M3 (C1, C2) builds the full columns on them.

- **TUI** (`iwilldo`): the sources pane (entries, then the selected source's lists), the plan (two rows of seven days, or today), the detail pane, overlays and dialogs; an input line that is the open editor (`EditEvent::Submit`/`Cancel`; Alt-Enter adds a newline), the search box (`NavEvent::SearchQuery` per keystroke; Enter leaves it, `/` returns), or a list dialog's filter; confirmations answer Enter/`y` and Esc/`n`, the date picker its shortcuts by number and `x` to clear. `q` quits when the keymap doesn't bind it. `Foreground`/`Background` follow the terminal's focus reports.
- **`iwilldo add <capture…>`**: a capture-only process; it sends `Capture` once the replica is loaded, succeeds on the core's `CloseWindow`, flushes the write and exits (without waiting for the network); otherwise it prints the editor's error or the toast and exits 1. `iwilldo keys` prints the keymap. Hidden for scripts: `iwilldo dev seed-space [NAME]` (a space without a server: what a first sync leaves) and `iwilldo dev tasks` (the replica's tasks, tab-separated).
- **GUI** (`iwilldo-desktop`): the same panes; a click is `Pointer::Click` (Shift: range, Ctrl/Super: toggle), a double click `Activate`, a checkbox `ToggleDone`, an entry click selects the source; a drag is one `Pointer::Drop { rows, at }` per gesture, `rows` being the dragged row or the selection it is in, and `at` computed from the rows as painted: on a row, `Top`/`Bottom` of its middle; above or below a list's rows, `DropAt::List` with `Top`/`Bottom`. The text line is quick capture, or the editor, search box or filter when one is open; Escape cancels. Window activation sends `Foreground`/`Background`; the theme follows `ThemeVm.dark`. `--ready-file` writes the painted layout (and rewrites it on change) for the headless tools.

## Testkit (`iwilldo-testkit`)

- `TestEnv::start()`: dev-oidc and an empty server in process on the testkit's own tokio runtime; tests are plain `#[test]`s.
- `env.device(user, name)`: a fresh replica and a runtime with `debug` on, held timers, memory session storage and the headless browser (`login_hint = user`; dev-oidc's ad-hoc user `user`, `user@example.com`); it points the core at its own proxy with `SetServer`, signs in, and waits until the first sync gave it a space.
- Each device reaches the server through its own TCP proxy: `set_online(false)` refuses new connections and cuts open ones (the event stream included).
- Helpers: `capture`, `toggle_done`, `rename`, `trash`, `schedule_today`, `command_on(title, CommandId)`, `invite`, `switch_space(id)`, `select(Source)`, `sync` (`SyncNow`, then wait), `restart` (a new process on the same replica and session), `second_process` (another process on the same replica), `snapshot` (the replica as another process loads it), `exports` (files of unsynced changes after a dataset change).
- Server control: `snapshot_server` (an online backup), `restore_server(snapshot)` (stop, start on a copy: a new server id), `reset_dataset` (stop, `reset_dataset`, start).
- `env.converge(devices)` syncs everyone until `assert_converged` holds: each device's replica file equals the server's per space, register for register; its outbox is empty; it knows the server's server and dataset ids; its core shows the current space's tasks as the server has them; and its pending count is zero (checked where one process holds the replica; see the gaps).
- Scenarios (`crates/testkit/tests/scenarios.rs`, `sessions.rs`): two users sharing a space by invite plus a second device (the M2 gate); offline edits on both devices then sync, with a restart while offline; a server restored from backup (the devices re-send what it lacks); a dataset reset (devices discard and re-pull without re-sending; the unsynced edit is exported); two processes on one replica syncing through `sync.lock` while a phone converges.

## Verification

- T0: `cargo nextest run -p iwilldo-runtime -p iwilldo-config -p iwilldo-tui -p iwilldo-desktop -p iwilldo-testkit`.
- T1 (`nix flake check`) runs all of them, the gpui `test-support` suite and the multi-process tests included.
- T2 (`nix run .#verify`) adds `desktop-shot` (the real GUI under headless sway on lavapipe, non-blank capture) and `desktop-wayland-e2e` (real Wayland input through wayvnc: a source click, a drag from the sources onto today's column, typing a capture, a key binding; checked with `iwilldo dev tasks`).

## Gotchas

1. `clap`'s `allow_hyphen_values` on a trailing `Vec` argument swallows later options: `iwilldo add milk --replica x` captured "milk --replica x". Not used; hyphen-leading captures need `--`.
2. A capture-only core can't place a capture before its replica is loaded and a space exists: `iwilldo add` waits for the first render past `Loading`, then sends `Capture`.
3. gpui-component's `InputState::set_value` emits no `Change`, and its Escape propagates when there is nothing to dismiss: bind Escape on an ancestor key context to cancel the editor.
4. Drop handlers: gpui hands a drop to the innermost hovered `on_drop` and takes the drag, so one handler per list body, computing the target from the recorded row bounds, gives exactly one event per gesture.
5. Clippy with only some crates selected builds `iwilldo-core` without its `testing` feature and fails on dead code there; run clippy on the workspace as T1 does.
