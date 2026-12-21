# M2 · B4: desktop runtime, config, testkit, and the desktop shells on the new core

Read `docs/briefs/README.md` first. Then PLAN.md §1 (Desktop shells, Desktop replica, Shared desktop config), §4 (desktop login), §6; ADR 0003 (§Effects, §Behaviour: desktop shared replica); `docs/spikes/s2-desktop.md` (what the spike proved, and how); `crates/runtime`, `crates/config`, `crates/tui`, `crates/desktop` as S2 left them (on the spike core); and Idid's `crates/testkit`.

## Goal

Move the desktop half from the spike core to `iwilldo-core`: the runtime performs every effect for real, the config maps keys (and key sequences) to `CommandId`s, testkit runs headless devices against the real server, and the TUI and GUI keep building and passing their tests on the new core with a minimal rendering (their full columns are M3 C1/C2).

## You own

- `crates/runtime/`, `crates/config/`, `crates/testkit/` (new), `crates/tui/`, `crates/desktop/`, `nix/desktop.nix`, `docs/runtime.md`.

## Requirements

- **Runtime**: `Store` on `iwilldo_store::DeviceStore` (one replica per profile, shared by processes; `ChangesSince` + the watcher → `ReplicaChanged`); `Http` on reqwest (rustls), with the `sync.lock` flock around sync POSTs; `Time` (`Now` with the local offset, `After`); `Auth` (OIDC Auth Code + PKCE on a loopback redirect `http://127.0.0.1:<port>/callback`, the browser opened via `xdg-open`; the session in a 0600 file under `$XDG_STATE_HOME/iwilldo/<profile>/`, or the Secret Service when one is running); `Platform` (`CopyText` via the Wayland/X clipboard, `OpenUrl`, `ListenEvents` as an SSE client feeding `ServerHint`, `CloseWindow`); `Widgets` ignored. A headless mode for testkit (no browser: auth from a dev-oidc token).
- **Config**: `config.toml` keymap with `CommandId` names, key sequences (`"g t"`), the defaults from `CommandId::default_keys`, unknown keys/commands reported; layout and theme sections; per-key docs for the help overlay.
- **Testkit**: N simulated devices (each a runtime on its own replica) + the real server in process + dev-oidc; scenario helpers (edit, sync, go offline, restart the server from a backup, reset the dataset); the PLAN §9 M2 gate scenario "2 testkit clients and the server converge", plus: offline edits on both then sync, a server restore (server-id rotation), a dataset reset (devices discard and re-pull without re-sending), two processes on one replica.
- **Shells on the new core** (minimal, M3 replaces them): the TUI renders the sources list and the plan days from the `ViewModel` and dispatches keys through the config keymap; `iwilldo add` sends `Event::Capture`; the GUI renders the same lists and sends `Command`/`Pointer::Drop`; keep the shared-replica multi-process test (now through `iwilldo add` + `Capture`) and the gpui test-support tests (adapted to the new events), and the headless screenshot app.

## Verify

T0; T1 `nix flake check -L`; T2 `nix run .#verify` (your GUI steps) on your branch rebased on `main`.

## Done when

T1 and T2 green with pass counts; the convergence scenario passes; `docs/runtime.md` covers effects, the shared replica, login and config.
