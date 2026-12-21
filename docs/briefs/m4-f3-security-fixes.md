# M4 · F3: fix round for the server security review

Read `docs/briefs/README.md` first. Then `docs/reviews/m4-security.md` (findings 1–8 and the M5 deployment checks), `docs/server.md`. The reviewer's scratch tests are at `<scratchpad>/sec/crates/server/tests/security_scratch.rs` (a scratch worktree of main): turn them into committed regression tests (inverted: they must now pass by the fix holding).

## You own

`crates/server/`, `crates/store/` (server side), `crates/migrate/` (archive permissions), `nix/server.nix`, `docs/server.md`, `docs/deviations.md` rows you propose.

## Decisions (follow them)

1. **Parse after auth.** Before authentication, only check JSON syntax without building a tree (`serde::de::IgnoredAny`), so statuses and bodies stay exactly as the fork's (T4 must stay at 0 diffs); authenticate; then parse. MCP and REST get their own body limit (1 MiB); `/api/v1/sync` keeps its larger limit but is user-only.
2. **Server-id rotation by a cursor past the log's end**: keep the rule (it detects restores), but rate-limit it to once per hour per database and log every trigger with the caller. A member can still force one rotation an hour (re-send cost only, no data loss): document it.
3. **Timeouts**: header read timeout, request body timeout, idle connection timeout (values in `docs/server.md`), with SSE streams exempt from the body/idle timeout but bounded by the token expiry they already have.
4. **Rate limits**: per authenticated caller (user or agent) and per IP before auth, defaulting to the fork's 300 requests/minute, configurable (`IWILLDO_RATE_LIMIT`); behind Caddy, trust `X-Forwarded-For` only from a configured proxy address. Cap concurrent event streams per user (default 8); the 9th gets 429. Answer 429 with the fork's body shape if it has one.
5. **Per-space server clocks**: the server's HLC for a space observes only that space's stamps (one `HlcClock` per space, created from the space's max stamp), so one member's skew never reaches another space.
6. **Permissions**: the database and WAL files 0600, `/data` 0700 (image and `ServerStore::open`), the legacy archive 0700/0600.
7. **503 body**: a generic message; the JWKS URL and error go to the log only.
8. **Names**: refuse control characters in user-visible names (space, agent, profile, invites) with 400; the CLI escapes what it prints.

Each with a fail-before/pass-after test. Propose deviation entries where behaviour differs from the fork (rate limit configurable; 429 on too many streams).

## Verify

T1, T2, T4 (2000 cases, 0 diffs) on your branch rebased on `main`.
