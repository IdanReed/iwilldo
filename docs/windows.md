# IWillDo on Windows

The terminal app (`iwilldo`) and the desktop app (`iwilldo-desktop`) for 64-bit Windows 10 and 11. They are the same programs as on Linux (`docs/tui.md`, `docs/desktop.md`); this file has what differs, and how they are built, checked and released.

## Installing

With [Scoop](https://scoop.sh):

```powershell
scoop bucket add idan https://github.com/IdanReed/scoop-bucket
scoop install idan/iwilldo
scoop update iwilldo          # later
```

That gives both commands, and the Start menu entries **IWillDo** and **IWillDo Quick Add** (under Scoop Apps). Nothing else has to be installed: the C runtime is inside the programs.

The programs are not signed. Scoop checks the download against the release's SHA-256.

To sync, join the tailnet (`docs/install.md`), then sign in from the app or with `iwilldo login`.

### A key for quick add

IWillDo registers no global key itself. Windows can start any Start menu shortcut by key:

1. In the Start menu, right-click **IWillDo Quick Add** → **Open file location**.
2. Right-click the shortcut → **Properties** → **Shortcut key**, and press for example Ctrl+Alt+A.

`scoop update` removes and recreates the shortcuts, which drops the key. A copy of the shortcut elsewhere in the Start menu folder (`%APPDATA%\Microsoft\Windows\Start Menu\Programs`) keeps it. With PowerToys, Keyboard Manager's "Open app" can bind a key to `iwilldo-desktop.exe --quick-add` instead; set "If already running" to "Start another".

## Files

| What | Where |
|---|---|
| Tasks, session, locks, exports | `%LOCALAPPDATA%\iwilldo\<profile>\` |
| Settings | `%APPDATA%\iwilldo\config.toml` |

- `XDG_DATA_HOME`, `XDG_STATE_HOME` and `XDG_CONFIG_HOME` win over these when they hold an absolute path. `HOME` is ignored: Git Bash sets it.
- Nothing is kept in Scoop's folders, so updating or uninstalling leaves the tasks alone.
- Profile names Windows reserves for devices (`con`, `nul`, `com1`…) are refused.
- **The session** (`session.json`) is encrypted with DPAPI for the Windows user: another user, or another machine, can't read a copy of it. A program running as the same user can, as it could read the Secret Service on Linux. It isn't in the Credential Manager, whose entries are limited to 2,560 bytes.

## Differences from Linux

- **Quick add** is a small window on top of the others, centred, rather than a layer-shell overlay.
- **Errors at start**: `iwilldo-desktop` is a GUI program and opens no console. Started from a terminal, it prints there; started from the Start menu, it shows a message box. A terminal doesn't wait for a GUI program, so the text can appear after the prompt.
- **Editing a description in the TUI** opens the `editor` from `config.toml`, else `%VISUAL%` or `%EDITOR%`, else Notepad. An editor that returns at once needs its waiting option, such as `code --wait`.
- **Links** open through the Windows shell, and only `http`, `https` and `mailto` ones.
- **Clipboard**: the Win32 clipboard; it keeps the text after the program ends.
- **Seeing another process's change** (the TUI showing what quick add saved) takes a few hundredths of a second when that process exits, as quick add and `iwilldo add` do. From one that stays open (the TUI beside the desktop app) it takes up to half a second: Windows reports no change to a file that is still open, so only the fallback check sees it. That check runs every 500 ms, against 5 s on Linux.

## Code

Windows-only code is in `crates/runtime/src/windows.rs` (DPAPI, clipboard, links), `crates/desktop/src/startup.rs` (console and message box) and `crates/tui/src/editor_process.rs`. `build.rs` of both programs adds the icon and the version info.

The icon is `crates/desktop/windows/iwilldo.ico`, from `iwilldo.svg` beside it. After changing the SVG, render it with `rsvg-convert -w N -h N` at 16, 24, 32, 48, 64 and 256 px and pack those into one `.ico`, the 256 px frame as PNG (uncompressed it alone is 260 KB).

## Checking

**On Windows**, `.github/workflows/windows.yml` (pushes to `main` that touch the code, and by hand):

- clippy and the tests of core, store, config, runtime, tui and desktop, with the MSVC target;
- the release build and zip, which must need no Visual C++ runtime DLL;
- the zip's programs: a task added and listed with `iwilldo`, and both windows of `iwilldo-desktop` opened, with a task typed into quick add and the main window inside the screen. The artifact `screenshots` shows them.

**From Linux**, for a quick answer: the GNU target type-checks everything, and wine runs the test programs of every crate but the desktop. It needs the Rust target `x86_64-pc-windows-gnu` and nixpkgs' mingw compiler (`pkgsCross.mingw-msvcrt-x86_64.stdenv.cc`, with `windows.pthreads`).

```sh
cargo clippy --target x86_64-pc-windows-gnu --all-targets -p iwilldo-tui -p iwilldo-desktop -- -D warnings
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --target x86_64-pc-windows-gnu -p iwilldo-runtime
```

Set `INSTA_WORKSPACE_ROOT` to the repo (`Z:/…`) for the TUI's snapshot tests under wine. The desktop app can't be judged this way: its shaders need Microsoft's compiler.

## Releases

A tag `desktop-v<version>` that matches `version` in the root `Cargo.toml` starts `.github/workflows/desktop-release.yml`. It runs all of `windows.yml`, then publishes the zip that run tested as a GitHub release with its `.sha256`. An existing release is never overwritten: bump the version. Pushing the tag is an approval step, like the other releases (`docs/deploy.md`).

The bucket `IdanReed/scoop-bucket` follows by itself: its Excavator job looks every four hours for a newer `desktop-v` release and updates the version and hash. `deploy/scoop/iwilldo.json` is the manifest to add there the first time, once the first release exists:

1. Copy it to `bucket/iwilldo.json` in the bucket.
2. Put the zip's hash from the release's `.sha256` in place of the zeros.
3. Check with `.\bin\checkver.ps1 iwilldo` and `.\bin\test.ps1`, then commit.

The manifest asks GitHub's API for the list of releases rather than using Scoop's plain `github` check, which only sees the "latest" release: this repo also releases the server (`v*`) and the phone app (`android-v*`).
