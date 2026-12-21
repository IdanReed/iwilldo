# M2 · B2: the server (sync, events, auth, management API, CLI, jobs, image) and dev-oidc

Read `docs/briefs/README.md` first. Then PLAN.md §1 (Server, Auth), §3 (protocol, dataset id), §4; ADR 0002 (§Sync protocol) and ADR 0003 (§Server); `crates/server/src/lib.rs` (the seam you implement), `crates/sync/src/api.rs` (the management API); and the plumbing reference, Idid's server (`~/local/projects/uhabits-clone/crates/server`: JWT/JWKS with `azp`/scope checks and ID-token refusal, server id, healthcheck, logs), `crates/dev-oidc`, `nix/server.nix` and its ADR 0004 Amendment 1.

## Goal

The axum server and its admin CLI on `iwilldo-store`'s `ServerStore`, with the seam (`AppState`, `authenticate`, `spaces_of`, `read_space`, `now`, `write_space`, `router`) that **B3** (MCP + REST, in parallel) builds on; plus `crates/dev-oidc` copied from Idid; plus the OCI image.

## You own

- `crates/server/**` except `src/mcp/**` and `src/rest/**` (B3's). Mount B3's routers in `router()` as the seam says; until B3 merges they're `todo!()` — keep your tests off those paths.
- `crates/dev-oidc/` (copy from Idid: Authentik-shaped discovery, JWKS, Auth Code + PKCE, rotating refresh tokens; rename to `iwilldo`).
- `nix/server.nix` (package, `dockerTools` image `ghcr.io/idanreed/iwilldo-server` built in T1 like Idid's, never pushed), `docs/server.md`.

## Requirements

- Config from env (`IWILLDO_*`: bind address, data dir, issuer, accepted client ids/audiences, `IWILLDO_TZ` default UTC, log format) and flags.
- Auth: OIDC bearer via JWKS (cached; 503 when unreachable), user upsert on every request (invites bind); agent tokens by SHA-256; `Accept` per route.
- `POST /api/v1/sync` per ADR 0002 (400 on any invalid change, `forbidden` spaces, memberships/profiles/agents in the response); `GET /api/v1/events` SSE with `EventHint`s for the caller's spaces (a broadcast fed by every write); the management API in `api.rs` (owner checks, 403/404/409); `GET /api/health` `{"ok":true}`.
- `read_space`/`write_space`: membership, generation throttle (once a minute per space, `IWILLDO_TZ`), stamping with the server HLC/node, all-or-nothing, SSE notify.
- Jobs: the trash purge every 15 minutes (`ops::purge_expired`); server-id lifecycle (`begin_serving`/`end_serving`).
- CLI: `serve`, `healthcheck`, `import-wbd <db-dir> --archive <dir> [--tz <zone>]` (calls `iwilldo-migrate`; prints its report), `reset-dataset`, `rotate-server-id`, `agent create|list|revoke` (create prints the token once).
- Space creation writes the inbox (`ops::ensure_inbox`).
- Tests: in-process axum + temp SQLite + dev-oidc, like Idid's: auth (expired, wrong audience, ID token, agent token on a user-only route), per-space isolation (a non-member can neither read nor write, via sync, events or the management API), invites binding, agent create/revoke, sync round trips, dataset reset seen by a client, SSE hint after a write, purge job, CLI commands.

## Verify

T0; T1 `nix flake check -L` (the image builds there) on your branch rebased on `main`.

## Done when

No `todo!()` in your files; T1 green with pass counts; `docs/server.md` documents env, routes, CLI and the image.
