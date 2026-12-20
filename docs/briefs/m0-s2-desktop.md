# M0 · S2-desktop: runtime, TUI, gpui GUI and the shared replica

Read `docs/briefs/README.md` first. Then PLAN.md §1 (Desktop shells, Desktop replica, TUI, Desktop GUI, Shared desktop config rows), §2, §5 (Layout, Keyboard), §6, §9 M0 (S2), §10 (gpui risk).

## Goal

Prove the desktop half of "one core, four shells" on this machine (NixOS, niri on Wayland, 16 cores): both desktop shells run the spike core (`crates/core`, read-only for you) **in process** on a shared runtime, two processes share one replica file, and gpui passes every check PLAN §9 lists. Three of the outcomes decide fallbacks that need the user's sign-off, so report them precisely.

## You own

- `crates/runtime/` (`iwilldo-runtime`), `crates/config/` (`iwilldo-config`), `crates/tui/` (`iwilldo-tui`, binary `iwilldo`), `crates/desktop/` (`iwilldo-desktop`, binary `iwilldo-desktop`)
- `nix/desktop.nix`
- `docs/spikes/s2-desktop.md` (your spike report)

## Build

1. **`iwilldo-runtime`**: runs `iwilldo_core::IWillDo` in process (crux_core's `Core`, no FFI) and performs every effect once, for every desktop process:
   - `Store` on rusqlite (bundled, WAL, `busy_timeout`) at `$XDG_DATA_HOME/iwilldo/<profile>/replica.db` (profile from `--profile`/`IWILLDO_PROFILE`, default `default`; a path override for tests). Schema: `tasks(id TEXT PRIMARY KEY, title, done, list, ord)`.
   - `Http` with reqwest (rustls) on a worker thread or a tokio runtime the runtime owns; `Render` notifies the shell (a channel or callback).
   - **Shared-replica watcher**: notices commits by *other* processes (inotify on the replica directory via the `notify` crate, plus `PRAGMA data_version` to tell foreign commits from our own) and sends `Event::ReplicaChanged`. A `sync.lock` file with `flock` gives single-flight sync (API only, nothing syncs yet).
   - Keep the threading simple and explicit: one thread owns the core; effects complete on workers and come back through a channel.
2. **`iwilldo-config`**: `~/.config/iwilldo/config.toml` (path overridable). `[keymap]` maps key strings (`"j"`, `"ctrl-k"`, `"space"`, `"shift-o"`) to `iwilldo_core::CommandId` serde names; defaults follow the fork's set for the spike's commands (`j`/`k` focus, `h`/`l` other list, `ctrl-j`/`ctrl-k` move, `ctrl-h`/`ctrl-l` move to the other list, `space` toggle). Unknown keys or commands are reported, not ignored silently. Unit tests. Both shells read it.
3. **`iwilldo-tui`** (ratatui `=0.30.2`, crossterm `=0.29.0`): binary `iwilldo`.
   - `iwilldo` opens the TUI: Inbox and Today side by side, focus highlight, `a` to add (a one-line input), the keymap from `iwilldo-config`, `q` to quit. It redraws when the runtime renders, including after `ReplicaChanged`.
   - `iwilldo add <title> [--list inbox|today]` sends `Start` + `Add` through the same runtime, waits for the write, and exits 0.
   - `TestBackend` buffer snapshots (insta) of the screen with data and focus.
4. **The shared-replica test** (in T1, so it runs in `nix flake check`): two real processes. Process A runs the runtime as the TUI does (a test helper binary, or the `iwilldo` TUI in a pty) on a temp replica; process B is the real `iwilldo add` binary (`env!("CARGO_BIN_EXE_iwilldo")`). Assert the task appears in A's view model **within 1 s**, with no server running. Repeat it enough times (e.g. 20) to show it isn't flaky, and include a case where A writes while B writes.
5. **`iwilldo-desktop`** (gpui `=0.3.0`, gpui_platform `=0.3.0`, gpui-component `=1.0.0`, exact pins):
   - A window with the two lists side by side, a gpui-component text input adding to Inbox, click to focus, a toggle per row.
   - gpui actions bound from `iwilldo-config`'s keymap dispatch `Event::Command`.
   - Mouse drag within and between the lists (`on_drag`/`drag_over`/`on_drop`) reaches the core as **one** `Event::Drag { from, from_index, to, to_index }` per gesture; the view computes `to_index` from the drop position and the core decides the rest.
   - `--replica <path>` and `--profile` like the TUI.
6. **`nix/desktop.nix`**: packages `iwilldo` and `iwilldo-desktop` (wrapped with the Wayland/Vulkan/fontconfig runtime libraries); `apps.desktop-shot`; `verify.t2`.

## The gpui checks (PLAN §9 M0; each one is a gate item, report each separately)

1. **Renders on niri/Wayland.** Launch it once on the user's session (`WAYLAND_DISPLAY` is set when they're logged in), for at most ~10 s, capture it if `grim` works there, then close it. If no session is available, say so.
2. **Text input works, IME included.** Automate what you can (a `test-support` test types into the input and the core receives `Add`). If IME (text-input-v3 via fcitx5/ibus) can't be exercised headlessly, write the exact manual steps for the user in your spike report.
3. **A keymap binds core commands**: a `test-support` test sends a keystroke and asserts the core state changed accordingly.
4. **A drag between two lists reaches the core as one gesture event**, and
5. **a `test-support` test drives that drag headlessly** (mouse down, moves, up across the lists), asserting exactly one `Drag` with the right indices and the resulting core state.
6. **One screenshot under a headless compositor, from a nix app**: `nix run .#desktop-shot -- <out.png>` starts a headless wlroots compositor (e.g. `cage` or `sway` with the headless backend) on lavapipe (mesa's Vulkan software ICD), launches `iwilldo-desktop` on a temp replica seeded with tasks, captures a PNG (`grim`), and fails if the image is blank or the app crashed. Add it as a `verify.t2` step. Commit one example PNG under `docs/spikes/` and look at it yourself.

If gpui's `test-support` tests can run inside the T1 sandbox, put them in T1; otherwise in `verify.t2`.

## Verify

- T0 while iterating; T1 `nix flake check -L`; T2 `nix run .#verify` (other tracks may add T2 steps on their branches; on yours, T2 = T1 + your steps).

## Done when

- T1 and T2 green on your branch rebased on `main`, with pass counts.
- Every gpui check reported as pass / fail / manual-needed with evidence; the shared-replica test's numbers (runs, worst latency).
- **Stop and report instead of working around** if: gpui fails a check on this desktop (the egui 0.38 fallback needs the user's sign-off), or the shared replica is fragile (the per-user daemon fallback needs sign-off).
