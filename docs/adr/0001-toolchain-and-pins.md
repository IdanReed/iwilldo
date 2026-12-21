# ADR 0001: Toolchain, flake layout and version pins

Status: accepted (2026-12-20, spike S1); confirmed by S2-mobile and S2-desktop (one amendment: gpui_platform's features).

## Flake layout

Copied from Idid (`~/local/projects/uhabits-clone`, its ADR 0001/0002):

- `flake.nix` (orchestrator-owned) imports `nix/rust.nix` and `nix/lint.nix`, plus any of the **track modules** `nix/{android,ios,desktop,server,wbd}.nix` that exist. Each module returns `{ packages, checks, apps, devShells, shellPackages, verify }` (all optional), merged by attribute.
- `nix/verify.nix` (orchestrator-owned) builds the tier entry points from each module's `verify.{t2,t3,t4,t5}` scripts: `nix run .#verify` (T2 = `nix flake check` + every `t2` step), `.#verify-e2e` (T3), `.#wbd-diff` (T4, arguments are passed through), `.#ux-shots` (T5).
- The nixpkgs, crane and rust-overlay locks start at Idid's revisions, so the toolchain, the Android SDK and the BoltFFI CLI come from the same store paths.
- One Cargo workspace (`crates/*`), edition 2024, `AGPL-3.0-or-later`. T1's Rust checks build the whole workspace in one crane derivation, so desktop native libraries (Wayland, xkbcommon, Vulkan loader, fontconfig) are `buildInputs` there.

## Pins

Rust: **1.100.1** (`rust-toolchain.toml`), targets aarch64/x86_64 Android and aarch64 iOS/iOS-sim.

Every crate below is pinned with `=` in the crate that uses it; `Cargo.lock` holds the rest. Upgrades are dedicated tasks.

| Crate | Pin | Why |
|---|---|---|
| `crux_core` | `=0.20.0` | Latest release (2026-08-07). Idid's tested set. |
| `crux_macros` | `=0.10.1` | Shipped with crux_core 0.20.0. |
| `crux_http` | `=0.20.0` | Paired with crux_core 0.20.0. |
| `facet` | `=0.46.5` | crux_core 0.20.0 pins it; any other facet duplicates `facet_core`. |
| `facet_generate` | `=0.19.1` | crux_core 0.20 asks `^0.19`; codegen only. Confirmed by S2. |
| `boltffi` + CLI | `=0.29.3` | The pairing crux's 0.20.0 tag tests. The CLI in `nix/boltffi.nix` must equal the crate (flake check `boltffi-version-pin`). 0.33.x exists but is unpaired with crux 0.20. Confirmed by S2-mobile. |
| `rusqlite` | `=0.43.0` (`bundled`) | Idid's version; one SQLite for device, desktop and server. |
| `ratatui` | `=0.30.2` | PLAN §1 (0.30 line); latest 0.30 patch. Confirmed by S2. |
| `crossterm` | `=0.29.0` | The backend ratatui 0.30 uses. Confirmed by S2. |
| `gpui` | `=0.3.0` | PLAN §1. Published 2026-12-09. Confirmed by S2. |
| `gpui_platform` | `=0.3.0`, `features = ["wayland", "x11"]` | Moves with gpui (pins `gpui =0.3.0`). It compiles no Linux backend without these features (S2-desktop). |
| `gpui-component` | `=1.0.0` | Pins `gpui =0.3.0` itself (optional dep); supplies text input, list, tree, Markdown. Confirmed by S2. |
| `rmcp` | not used | B3 (M2): rmcp 3.16.0 answers 406/415 as plain text and rejects JSON-RPC batches, so it can't match the fork's wire behaviour; `/api/mcp` is a hand-rolled stateless JSON-RPC handler (PLAN §1's fallback, `docs/mcp.md`). |
| `rrule` | `=0.14.0` | Latest; RRULE expansion (M1 A-domain). |
| `axum` | `0.8` (lock: 0.8.9) | Idid's server stack. |

Android, iOS and the emulator follow Idid's ADR 0002/0003 tables (AGP 9.5.3, Gradle 9.9.2, JDK 21, Kotlin 2.4.21, Compose BOM 2026.11.01, compileSdk 37.2 / minSdk 28, NDK 28.2.13676358, system image `android-37.0;google_apis;x86_64`; xtool + Xcode 27.1 SDK). *(S2 copies them and records any change here.)*

IWillDo-specific runtime names, so Idid and IWillDo never share state on this machine:

- caches under `~/.cache/iwilldo/` (per checkout/worktree where a tool would otherwise share build dirs);
- AVD `iwilldo-api37_0` on emulator port **5582** (`IWILLDO_EMULATOR_PORT`);
- desktop data `$XDG_DATA_HOME/iwilldo/<profile>/replica.db`, config `~/.config/iwilldo/config.toml`, tokens `$XDG_STATE_HOME/iwilldo/`.

## Consequences

- Bumping Crux or BoltFFI changes `Cargo.toml`s, `nix/boltffi.nix` and this ADR together (Idid ADR 0002's 0.21 upgrade notes apply).
- gpui, gpui_platform and gpui-component move together, in one task.
- A failed S2 check on gpui, the shared replica or Crux/BoltFFI triggers the PLAN §9 M0 fallback, which needs the user's sign-off.
