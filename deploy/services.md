<!--
BBS TARGET: docs/services.md
WHERE:  the table that holds Ido's row (10311), right after it.
        overview-sync matches the port and the image tag against
        stacks/iwilldo/compose.yaml; auth-column-parity checks the auth cell
        against the Caddyfile handle (no `import protected` here).
        [CONFIRM] the anchor, and the auth-column word the lint expects for a
        bearer-only service with its own OIDC client (Ido's row is the
        closest precedent; "OIDC*" below).
Copy the table row below.
-->

| IWillDo          | fast      | 127.0.0.1:10312 | OIDC*           | `ghcr.io/idanreed/iwilldo-server:0.1.0` | Weekly planner (the Rust rewrite of Ido, deployed next to it until the migration; repo `idan/iwilldo`), built by Nix and published to GHCR by that repo's release workflow on a `v<version>` tag (BARE image tag, no `v`). One container, one SQLite file (`/mnt/fast/iwilldo/iwilldo.db`, `sqlite_backup`); after the migration also `/mnt/fast/iwilldo/legacy-archive/` (what IWillDo cut from Ido). *Bearer only, no forward auth, no web UI: the Android, iPhone, TUI and desktop apps sign in through `iwilldo-oidc.yaml` (a PUBLIC PKCE client, redirects `com.idanreed.iwilldo:/oauth2redirect` and the loopback `http://127.0.0.1:<port>/callback`, refresh tokens via `offline_access`), and the server verifies their access tokens against the JWKS; Claude Code uses an agent token on `/api/mcp` and the REST subset. Bound to `iwilldo-users`. No secrets. Boot never calls Authentik: the JWKS is fetched lazily over the tailnet (`auth.idanreed.com` pinned to `100.64.0.1`). The image has no shell; its healthcheck is `iwilldo-server healthcheck`; admin commands run as `docker compose run --rm iwilldo <command>` |
