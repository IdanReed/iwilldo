# Spike S2-desktop: runtime, TUI, gpui GUI and the shared replica

Status: **done**. Both desktop shells run the spike core in process on one runtime, two processes share one replica file, and gpui passes every check PLAN §9 M0 lists on this desktop (NixOS, niri on Wayland, 16 cores). **Neither fallback is needed:** no egui (gpui held up on all six checks) and no per-user daemon (the shared replica showed no fragility over 400 cross-process round trips and 3600 concurrent writes).

One part needs a person: typing through a real IME (fcitx5 or ibus over text-input-v3). Everything below the protocol is tested; the steps for the live check are at the end of check 2.

## What was built

```
 iwilldo (TUI, `iwilldo add`)   iwilldo-desktop (gpui)        tests (gpui test-support)
      │ keys → keymap → Event          │ actions/clicks/drags → Event      │
      ▼                                ▼                                    ▼
 iwilldo-runtime::Runtime ───────────────────────────────          InlineRuntime
   core thread: crux Core<IWillDo> ── Render → shell callback       (same core + store,
   store worker: rusqlite (WAL, busy_timeout, BEGIN IMMEDIATE)       on the test thread)
   http worker: tokio + reqwest (rustls)
   watcher: inotify on the replica dir → store worker: PRAGMA data_version
            changed? → Event::ReplicaChanged          sync.lock: flock (single-flight API)
                     ▲
   $XDG_DATA_HOME/iwilldo/<profile>/replica.db  ◀── shared by every desktop process
```

- **`crates/runtime` (`iwilldo-runtime`)**:
  - `Runtime::start(replica, on_render)` runs `iwilldo_core::IWillDo` in crux's `Core` on its own thread. Effects complete on workers and come back over one channel; the core thread resolves them, so the core only ever runs on that thread.
  - `Store`: `store::Store` on rusqlite (bundled), with WAL, `synchronous=NORMAL`, a 5 s `busy_timeout`, and the schema `tasks(id TEXT PRIMARY KEY, title, done, list, ord)`. A `Put` is one `BEGIN IMMEDIATE` transaction, so two writers queue instead of failing a lock upgrade.
  - `Http`: reqwest (rustls) on a one-worker tokio runtime that the runtime owns.
  - `Render`: the core thread drains its queue, then calls the shell's callback once with the new `ViewModel`.
  - **Watcher** (`watch.rs`): `notify` (inotify) watches the replica's directory. Any non-read event on `replica.db*` makes the store worker run `PRAGMA data_version`, which changes for a connection only when *another* connection commits. Our own writes never trigger a reload. A foreign commit becomes `Event::ReplicaChanged`.
    - A commit writes the WAL before it publishes the WAL index in shared memory, which inotify can't see, so each event also schedules re-checks at +25, +150 and +600 ms.
    - A 5 s fallback poll covers a watcher that failed to start; `Runtime::watcher_degraded()` reports that case.
  - `paths.rs`: `--replica`, else `--profile`, else `IWILLDO_PROFILE`, else `default`, resolved under `$XDG_DATA_HOME` (or `~/.local/share`). A profile name that could escape the directory is rejected.
  - `lock.rs`: `SyncLock::try_acquire(dir)` takes `sync.lock` with `flock` (std `File::try_lock`). This is the API only; nothing syncs yet.
  - `Runtime::flush()` blocks until every effect requested so far has completed. `iwilldo add` uses it to wait for its write.
  - **`InlineRuntime`**: the same core and store, run synchronously on the calling thread. gpui's test scheduler flags any wake from another thread as non-determinism, so the gpui tests use this.
  - **A guard for the spike core.** The spike core replaces its rows with whatever a `Load` returns. If a `ReplicaChanged` load is answered before our own queued `Put` lands, the new task vanishes from the view until the next foreign commit. The runtime spots a load answered while a `Put` is in flight, and reloads once the writes land. Test: `a_load_racing_our_own_write_does_not_hide_it`, which fails 3/3 with the guard disabled. See the contract request below.
  - Tests (17): paths, the store (upsert, data_version telling foreign commits from our own, unknown list), the lock, persistence across runtimes, renders reaching the shell, another runtime's commit seen within 1 s, the load race, the sync lock, HTTP against a local listener (success, and a refused connection), and `InlineRuntime`.
- **`crates/config` (`iwilldo-config`)**: `~/.config/iwilldo/config.toml` (`$XDG_CONFIG_HOME`, overridable with `--config`). `[keymap]` maps key strings to `CommandId` serde names on top of the defaults, the fork's keys: `j`/`k` focus, `h`/`l` the other list, `ctrl-j`/`ctrl-k` move, `ctrl-h`/`ctrl-l` move to the other list, `space` toggle.
  - `"none"` unbinds a key.
  - Key strings use gpui's `modifier-…-key` syntax and have one canonical spelling. A lone capital letter means shift (`O` → `shift-o`); `Ctrl-N` → `ctrl-n`.
  - Everything wrong in the file is reported as an `Issue` and the rest still applies: an unknown setting, a bad key or modifier, an unknown command, a non-string value, two spellings of one key, a TOML syntax error, an unreadable file.
  - Both shells show the issues: on the TUI's notice line and in the GUI's notice area.
  - Tests: 9.
- **`crates/tui` (`iwilldo-tui`, binary `iwilldo`)**, on ratatui `=0.30.2` and crossterm `=0.29.0`:
  - `iwilldo` opens the TUI: Inbox and Today side by side, a focus marker plus reversed video, `a` opens a one-line input, `q` quits.
  - Keys go through the keymap. The help line is generated from it, so remaps show there.
  - It redraws on every runtime render, `ReplicaChanged` included. Terminal input is read on its own thread into the same channel as renders, so neither waits on the other.
  - It asks for the kitty keyboard protocol when the terminal supports it, so `ctrl-h`/`ctrl-j` are never confused with Backspace/Enter.
  - `iwilldo add <title…> [--list inbox|today]` sends `Start` + `Add` through the same runtime, waits for the write, and exits 0.
  - Tests (12): keys to config spellings; app tests (the default keymap sends each command, the add input, cancel/quit, a remapped key); insta `TestBackend` snapshots (data with focus, the input line, loading with a config problem); and the help line following the keymap. The shared-replica tests are listed below.
- **`crates/desktop` (`iwilldo-desktop`)**, on gpui `=0.3.0`, gpui_platform `=0.3.0` (with its `wayland` and `x11` features, which are **not on by default**) and gpui-component `=1.0.0`:
  - `TasksView` puts the gpui-component `Input` (Enter → `Add` to Inbox) above the two lists. A click on a row sends `Focus`; the per-row toggle sends `Toggle` and stops propagation.
  - Key bindings come from `iwilldo-config`, bound in the `TaskLists` key context as one `RunCommand { command }` action, which the view forwards as `Event::Command`. Typing in the input never fires a command.
  - Drag: each row has `on_drag`, and each list body has one `on_drop` plus `on_drag_move` for the insertion line. At the drop, `to_index` is the number of painted rows whose midpoint is above the release point, counted in the list as displayed before the drag, which is the core's contract. Exactly one `Event::Drag` goes out per gesture.
  - Row and list bounds are recorded with `canvas` prepaint callbacks. Debug selectors are not used, because T1 runs release builds, which don't record them.
  - Flags: `--replica`, `--profile` and `--config`, plus a hidden `--ready-file`. It writes the painted layout two frames after the first render with loaded data, for the headless tools.
  - Wayland app id: `com.idanreed.iwilldo`.
- **`nix/desktop.nix`**:
  - `packages.iwilldo` and `packages.iwilldo-desktop`, one crane build, with `LD_LIBRARY_PATH` wrapped to wayland, xkbcommon, the Vulkan loader, fontconfig, freetype and the X11 libraries.
  - `apps.desktop-shot` and `apps.desktop-wayland-e2e`.
  - `verify.t2` runs both.

## The gpui checks

### 1. Renders on niri/Wayland: **pass** (no pixel capture of the live session)

The app was launched once on the user's niri session, for 0.79 s, on a scratch replica (`niri unstable 2026-05-21`, output DP-1 at scale 1.25).
- niri mapped and focused the `com.idanreed.iwilldo` window and tiled it at 1524×1682.
- The loaded lists were presented within 0.73 s. The ready file is written only after two frames presented after load, and gpui draws only on the compositor's frame callbacks.
- The layout it wrote shows the fractional scale applied: rows are 29.6 logical px, and the two lists are 742.4 px each, side by side.
- Nothing was logged, and the app exited cleanly on SIGTERM.

I did not take a screenshot. niri reported `tile_pos_in_workspace_view: null` for the new window, so there was no window-only region for `grim -g`. Capturing the whole output would have recorded the rest of the screen, and niri's own `screenshot-window` always overwrites the clipboard. To see it yourself (10 s):

```sh
nix run .#iwilldo -- add --replica /tmp/iwd.db "Buy milk"
nix run .#iwilldo-desktop -- --replica /tmp/iwd.db
```

### 2. Text input works, IME included: **pass** for everything up to the IME protocol; **manual-needed** for a live IME

- **test-support** (`typing_in_the_input_adds_to_inbox`): a click focuses the gpui-component input, and `simulate_input("Buy milk")` types it. The `l` and `k` stay text and fire no command. Enter sends exactly `Add { list: Inbox, title: "Buy milk" }`, the core's Inbox gains it, and the input clears.
- **IME composition** (`ime_composition_commits_before_adding`): `replace_and_mark_text_in_range` twice (preedit `に`, then `にほん`, marked `0..3`, composing), then `replace_text_in_range(None, "日本")` commits it (no marked range). No event is sent during composition; Enter adds `日本`.
  - These are exactly the calls gpui's Wayland backend makes for text-input-v3. In `gpui_platform_linux` `wayland/client.rs` and `window.rs`, `PreeditString` → `ImeInput::SetMarkedText` → `replace_and_mark_text_in_range(None, …)`, and `CommitString` → `ImeInput::InsertText` → `replace_text_in_range(None, …)`.
- **Real Wayland keyboard** (`desktop-wayland-e2e` step 2): the real binary under headless sway gets a click and `type "Typed on Wayland"`, then Enter, through wayvnc's virtual keyboard (real `wl_keyboard` events). The replica gains the task in the Inbox.
- **Manual (no IME daemon runs on this desktop).** With fcitx5 (`i18n.inputMethod.enable = true; type = "fcitx5"; fcitx5.addons = [ pkgs.fcitx5-mozc ];` and a re-login, so niri's `text-input-v3` reaches fcitx5):
  1. `nix run .#iwilldo-desktop -- --replica /tmp/iwd.db`
  2. Click the "Add to Inbox…" field and switch fcitx5 to Mozc (Ctrl+Space by default).
  3. Type `nihon`. The underlined preedit `にほん` shows in the field, and the candidate window sits at the caret.
  4. Space picks `日本`, and Enter commits it. Nothing is added yet.
  5. Enter again: `日本` appears at the end of Inbox.
  6. Switch back to plain input; `j`, `k` and space in the field are text.
  - The same works with ibus (`type = "ibus"`).

### 3. A keymap binds core commands: **pass**

- `keymap_bindings_drive_core_commands` (test-support) sends real keystrokes `j`, `ctrl-j`, `space`, `l`, `ctrl-h`, `k` and `ctrl-k`. They reach the core as exactly those seven `Event::Command`s, and the core's state follows: focus, order, done, a move across, a move up. The view then shows what the core decided.
- `the_config_keymap_is_what_gets_bound` loads `x = "toggle_done"` and `space = "none"` from TOML: space then does nothing and `x` toggles.
- On the real binary, `desktop-wayland-e2e` step 3 clicks a row, then presses `space` through the virtual keyboard, and the replica row becomes done.

### 4. A drag between two lists reaches the core as one gesture event: **pass**

- The view's only drop handler is the list body's `on_drop`, and it sends one `Event::Drag { from, from_index, to, to_index }`. The core decides the rest. The suite for check 5 asserts exactly one event per gesture, and none for a drop outside the lists or a press below gpui's 2 px threshold.
- **On the real binary under a real compositor** (`desktop-wayland-e2e` step 1): a held drag from Inbox row 0 to the lower half of Today row 0, as `wl_pointer` events through wayvnc's virtual pointer. The replica ends with Today = `delta,alpha`. 5/5 consecutive runs passed.

### 5. A `test-support` test drives a drag headlessly: **pass**

Each test is mouse down, eight moves, then mouse up, through gpui's real event dispatch against the real `TasksView`:
- `a_drag_between_lists_is_one_gesture_event`: the insertion hint shows `(Today, 1)` while hovering. Exactly `Drag { from: Inbox, from_index: 0, to: Today, to_index: 1 }` is sent, and the core ends with Inbox `[bravo, charlie]` and Today `[delta, alpha]`. The view matches, and the hint clears.
- `a_drag_onto_the_top_half_inserts_above`: `to_index: 0`.
- `a_drag_within_a_list_reorders`: `Inbox 0 → Inbox 2`, giving `[bravo, alpha, charlie]`. The index counts the list as displayed before the drag.
- `a_drop_below_the_rows_appends`: `to_index = len`.
- `a_drop_outside_the_lists_or_a_plain_click_is_no_drag`: no event for the drop, and only `Focus` for the click.

These run in T1 (`nix flake check`): the test platform needs no display or GPU, and its `NoopTextSystem` needs no fonts. The whole suite is 11 tests.

### 6. One screenshot under a headless compositor, from a nix app: **pass**

`nix run .#desktop-shot -- <out.png>`:
- Starts a private headless sway (wlroots headless backend, the pixman renderer, 1280×800, no borders, everything under a temp `XDG_RUNTIME_DIR`/`HOME`).
- Seeds a temp replica with `iwilldo add`.
- Runs the real wrapped `iwilldo-desktop` on lavapipe (`VK_DRIVER_FILES` = mesa's `lvp_icd`) with pinned fonts (`FONTCONFIG_FILE` with IBM Plex and DejaVu).
- Waits for `--ready-file`, captures with `grim`, and fails if the app died or the PNG has fewer than 16 colours.

The committed example `docs/spikes/s2-desktop-shot.png` is 1280×800 with 1738 colours, and I looked at it: the add field, Inbox (3) and Today (2) with their tasks and toggles, in IBM Plex Sans. It is a T2 step.

## The shared replica

`crates/tui/tests/shared_replica.rs`, in T1. Real processes, one replica file, no server:

- **`iwilldo_add_reaches_a_running_runtime_within_one_second`**: process A is this test, running `Runtime` exactly as the TUI does. Process B is the real `iwilldo add` binary (`CARGO_BIN_EXE_iwilldo`), run 20 times, alternating lists. Each task must reach A's view model within 1 s of spawning B.
- **`concurrent_writers_lose_nothing`**: 5 rounds. In each, 6 `iwilldo add` processes run while A bursts 30 adds of its own. A's view must converge to exactly the expected set within 1 s of the last B exiting. At the end, a fresh runtime reloads the file and must hold exactly the 180 tasks.
- **`iwilldo_add_reaches_the_real_tui_in_a_pty`**: the real `iwilldo` TUI runs in a pseudo-terminal. 5 `iwilldo add` runs must each be drawn within 1 s. Then `q` must exit 0.

Numbers over 20 back-to-back runs of the suite (debug build, this machine):

| Case | Runs | Worst | Limit |
|---|---|---|---|
| `iwilldo add` spawn → A's view model | 400 | **7.27 ms** (per-run means 2–3 ms) | 1 s |
| last B exits → A converged (A and B writing together) | 100 rounds, 3600 writes, 0 lost | **1.40 ms** | 1 s |
| `iwilldo add` spawn → drawn by the real TUI | 100 | **19.14 ms** | 1 s |

## Commands

```sh
nix run .#iwilldo -- [--replica PATH | --profile NAME] [--config PATH]      # the TUI
nix run .#iwilldo -- add "Buy milk" [--list today]                          # quick capture
nix run .#iwilldo-desktop -- [--replica PATH | --profile NAME] [--config PATH]
nix run .#desktop-shot -- out.png        # headless sway + lavapipe capture
nix run .#desktop-wayland-e2e            # real Wayland pointer drag, typing, key binding
cargo nextest run -p iwilldo-runtime -p iwilldo-config -p iwilldo-tui -p iwilldo-desktop
```

## Gotchas

1. **gpui_platform 0.3.0 enables no Linux backend by default.** It depends on `gpui_platform_linux` with `default-features = false`, so it needs `features = ["wayland", "x11"]` to compile the Wayland and X11 backends in.
2. **gpui's test scheduler rejects cross-thread wakes.** It records "Detected activity on thread …" as non-determinism, so a threaded runtime can't feed a `#[gpui::test]`. Use a same-thread core (`InlineRuntime`) and the same `futures` channel the app uses.
3. **`debug_bounds`/`debug_selector` return `None` without `debug_assertions`**, and crane builds T1's tests in release. Record element bounds yourself, with a `canvas` prepaint.
4. **An absolute `canvas` without insets sits at its static position, not the parent's origin.** It came out one input-height low, so the click missed the input. Always add `.top_0().left_0()`.
5. **A headless wlroots seat has no input devices.** `swaymsg seat … cursor press` then reaches no client, because the seat has no pointer capability. wayvnc adds virtual pointer and keyboard devices, and vncdotool scripts them, including press, hold, move and release.
6. **`on_next_frame` runs before that frame is presented**: two hops mean the frame is on screen (as gpui's own `platform_smoke` does). Gate on the view model being loaded, not on the first window frame, or captures show "Loading…".
7. **WAL commits publish through shared memory, which inotify can't see.** Re-check `data_version` shortly after each filesystem event. Keep reads from triggering checks, too, since inotify reports our own reads as access events.
8. **`ratatui::init()` must run before the input thread starts**, because the keyboard-enhancement query reads the terminal. In a pty with nothing answering, that query times out after about 2 s, so give the first frame a few seconds in tests.
9. **niri:** `screenshot-window` always copies to the clipboard, and `niri msg windows` may report `tile_pos_in_workspace_view: null` for a just-opened window.

## Contract requests

- **`crates/core`: a load must not drop the core's own writes that haven't landed yet.**
  - Today `Internal::Loaded` replaces `model.rows` wholesale, so a `ReplicaChanged` load answered before an in-flight `Put` hides the new row until the next foreign commit. The runtime works around it (it reloads after the writes land).
  - The real core should instead merge loaded rows with pending local writes, or sequence its loads after its own writes. That comes naturally with M1's per-field registers and outbox.
- **Spike limitation, no change asked of M0:** `Put` stores whole rows. If A relayouts a list while B toggles a row in it, A's write can overwrite B's `done` with a stale value. That is last-writer-wins per row, not per field, and M1's per-field registers remove it. Two adds or two toggles of different rows never conflict, and the concurrent test shows nothing is lost.

## Not done here (later milestones)

- No golden comparison for screenshots: the shot is checked for content, not pixels. Goldens come with the M3 screens (T2 "compared with goldens").
- No `--quick-add` popup (M3), and no sync or login, since the runtime has no auth yet.
