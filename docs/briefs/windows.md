# Brief: Windows builds of the TUI and the GUI, installed with Scoop

User request, 2026-12-22: the desktop app and the TUI must be installable with Scoop, from the existing bucket `IdanReed/scoop-bucket`.

Read CLAUDE.md, `docs/briefs/README.md`, `docs/desktop.md`, `docs/tui.md` and the header of `.github/workflows/release.yml` first.

## Result

`scoop bucket add idan https://github.com/IdanReed/scoop-bucket` then `scoop install idan/iwilldo` gives a working `iwilldo` (TUI and CLI) and `iwilldo-desktop` on 64-bit Windows 10 or 11, with Start menu shortcuts for the GUI and its quick add.

## You own

- `crates/runtime` (platform, auth, session, paths, lock, watch) and the config path in `crates/config`: the Windows side only.
- In `crates/desktop` and `crates/tui`: `Cargo.toml`, `build.rs`, `main.rs`, and the smallest possible edits elsewhere. Two other agents are changing the views, input and rendering of both crates on other branches: leave those alone, and put Windows code in new files.
- `.github/workflows/desktop-release.yml` and `.github/workflows/windows.yml`, `deploy/scoop/iwilldo.json`, `docs/windows.md`.

Linux behaviour must not change. No existing test is weakened, skipped or deleted; tests that rely on Unix (mode bits, shell-script stand-ins) become `#[cfg(unix)]`, each with a Windows counterpart where the behaviour exists there.

## Decisions

- **Target:** `x86_64-pc-windows-msvc`, C runtime linked statically, so nothing else has to be installed.
- **Files:** data and session under `%LOCALAPPDATA%\iwilldo\<profile>\`, config at `%APPDATA%\iwilldo\config.toml`. The `XDG_*` variables still win when set and absolute (tests use them). Nothing is kept in Scoop's own folders, so an update or uninstall never touches the replica.
- **Session:** a file encrypted for the Windows user with DPAPI (`CryptProtectData`), never plaintext. Not the Credential Manager: it caps an entry at 2,560 bytes, and access plus refresh token can exceed that. The `session.json` semantics stay: shared by every process of a profile under the session lock, written atomically.
- **Locks:** Windows file locks are mandatory, not advisory as `flock` is: check that nothing reads or replaces a file while its own lock is held.
- **Clipboard and browser:** native calls. Opening a URL must not go through `cmd /c start` (`&` in a URL would be parsed by the shell).
- **GUI:** no console window (`windows_subsystem = "windows"` in release builds), but errors at startup must still reach the user. An icon and version info in the exe. The Wayland and X11 features become Linux-only. Quick add is an ordinary small always-on-top window, since there is no layer shell. No global hotkey in this round; document how to bind the shortcut.
- **Tag:** `desktop-v<version>`, which must match the workspace version, builds `iwilldo-windows-x86_64.zip` with both exes, the licence and a `.sha256` beside it, and creates the GitHub release. It must not become "latest" ambiguity for the bucket: the manifest's `checkver` matches only `desktop-v` tags, since the repo also gets `v*` (server) and `android-v*` releases.
- **Manifest:** one package `iwilldo`, `bin` both exes, `shortcuts` for the GUI and quick add, `checkver`, `autoupdate` with the hash from the `.sha256`. Follow `bucket/herdr.json` in the bucket and its schema and tests. Draft it at `deploy/scoop/iwilldo.json`; the orchestrator publishes it.
- **Actions** are pinned by commit SHA, permissions are minimal, and `${{ }}` never goes unquoted into a shell.

## Verifying

- Here: `cargo check` and `clippy` for a Windows target. A cross toolchain comes from nixpkgs (mingw) in a dev shell or `nix run`; if gpui can't be checked with the GNU target, check the other crates and say so. T1 must stay green.
- On Windows: `.github/workflows/windows.yml` on `windows-latest` builds both exes and runs the tests of `runtime`, `config`, `store`, `core`, `tui` and what of `desktop` runs headless, then a smoke test of the zip's exes: `iwilldo --version`, `iwilldo add` into a temporary profile and `iwilldo status`, and `iwilldo-desktop --version`. It runs on pushes to main that touch the code, and by hand.
- You don't push. The orchestrator pushes and passes CI's results back.

## Report

Commits on branch `windows`, what is verified and how, what only a real Windows PC can show, and any core or view change you need from another track.
