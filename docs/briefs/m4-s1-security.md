# M4 · S1: security review of the server (read-only, then a fix round)

Read CLAUDE.md, PLAN.md §4, ADR 0002/0003, `docs/server.md`, `docs/mcp.md`, `docs/rest.md`, `docs/sync.md`, `docs/reviews/m1.md`, `docs/reviews/m2.md` (don't re-report fixed findings).

## Goal

PLAN §9 M4: `/security-review` on the server — auth, membership, input limits, per-space isolation, agent tokens. Use the `security-review` skill if available, plus your own review of `crates/server`, `crates/store` (ServerStore), `crates/dev-oidc` (only as it affects tests), `deploy/` drafts if present, and the OCI image definition in `nix/server.nix`.

## Scope

- Authentication: JWT validation (alg pinning, `kid` handling, issuer/audience/azp, expiry/leeway, ID tokens refused), JWKS caching/refresh and failure modes, agent tokens (generation entropy, constant-time-safe lookup by hash, revocation), the `Accept` matrix per route.
- Authorization: every route (sync, events, management API, MCP, REST) checks membership per space and owner-only actions; no cross-space reads through ids, anchors, search, SSE, or error messages.
- Input: body size limits, batch limits, string/array bounds, path parameters, JSON depth, query parameters; MCP JSON-RPC edge cases (batches, notifications, unknown methods).
- Abuse: rate limiting or its absence (document), slowloris/SSE connection limits, large sync pulls.
- Data: SQLite file permissions in the image, secrets in logs, error leakage, the CLI's token printing.
- The image: non-root, read-only rootfs compatibility, no shell, healthcheck.

## Output

`docs/reviews/m4-security.md` with confirmed findings (severity, file:line, scenario, fix) — verify each with a test in a scratch worktree of your own. Commit only that file on a branch in your own worktree. The orchestrator then runs a fix round.
