# M4 · H1 ownership (amends m4-h1-hardening.md "You own" while F3 runs)

F3 runs at the same time and owns `crates/server/`, `crates/store/src/server.rs`, `crates/migrate/`, `nix/server.nix`. So H1 owns:

- `crates/testkit/`, `nix/e2e.nix` (new; already listed in `flake.nix` `trackModules`, give it `verify.t3` for the multi-device step), `docs/e2e.md`;
- fixes in `crates/runtime/`, `crates/sync/`, `crates/domain/`, `crates/store/src/{device,registers}.rs`, and the core's data half (`crates/core/src/data.rs`, `crates/core/src/data/`, `effects.rs`, `event.rs` additively);
- not `crates/core/src/ui*` or `view_model.rs` (the core text batch K1 will own them), not the shells, not the server.

A fix needed in the server, the server store, the ui half or a shell: write the failing test in your scratch directory (not committed, never `#[ignore]`d), and list it with its path and the failure under "Requests" in your report; the orchestrator routes it to the owner. Emulator console port 5586 (`IWILLDO_EMULATOR_PORT=5586`); T3 uses 5582 and P3 5584.
