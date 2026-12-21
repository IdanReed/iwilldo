# M5 prep · D1: deploy drafts, CI workflow and install guide (repo-only)

Read `docs/briefs/README.md` first. Then PLAN.md §1 (Name row), §4, §9 M5 (steps 1–4); `docs/server.md`; `docs/reviews/m4-security.md` ("Deployment checks for M5"); and Idid's equivalents as the reference: `~/local/projects/uhabits-clone/deploy/`, its `docs/deploy.md`, `.github/workflows/`, `docs/install-ios.md` (read-only; copy and adapt).

**Hard limits:** this track writes files in this repo only. Never read or write `~/local/projects/server/BasicBastardSelfhosted` (BBS) — the drafts are adapted from Idid's drafts, and the BBS integration happens at M5 with the user's approval. Never push, never create remotes, never publish images or releases, never touch Authentik, Komodo or any live host.

## You own

`deploy/` (new), `.github/workflows/` (new), `docs/deploy.md`, `docs/install.md`.

## Produce

- `deploy/compose.yaml` for `stacks/iwilldo`: the image `ghcr.io/idanreed/iwilldo-server:<version>` (pinned by digest at deploy time), bound to `127.0.0.1:10312`, data in `/mnt/fast/iwilldo` (0700, uid 1000), env (`IWILLDO_*`: issuer `https://auth.idanreed.com/application/o/iwilldo/`, accepted client ids, `IWILLDO_TZ=America/Chicago`, rate limits), the image's own healthcheck, restart policy, no published ports beyond loopback.
- `deploy/caddy.iwilldo` vhost for `iwilldo.svc.idanreed.com`: tailnet only (as Ido/Idid), bearer-only (no forward-auth: the apps are the only clients), request body limits and timeouts per the security review until F3's server-side limits land, SSE-friendly settings (`flush_interval -1`), and stripping hop-by-hop/forwarded headers as Idid's does.
- `deploy/authentik-iwilldo.yaml` blueprint draft: one public OAuth2/OIDC provider + application `iwilldo` (Authorization Code + PKCE, no client secret), redirects `com.idanreed.iwilldo:/oauth2redirect` and the desktop loopback (`http://127.0.0.1:*/callback` per Authentik's regex redirect syntax), scopes `openid profile email offline_access`, access tokens 5 min, refresh 90 days rotated, `email_verified` mapping (check what Authentik's default mapping emits and say so), bound to a new group `iwilldo-users`.
- `deploy/sqlite_backup`, Gatus probe and Glance tile snippets, and a `docs/services.md` row, as text in `deploy/` (BBS-ready, not applied).
- `.github/workflows/release.yml`: on a `v*` tag, build `nix build .#server-image` and push to GHCR with the version tag; on an `android-v*` tag, build and attach a signed APK (signing from repository secrets; reference Idid's) — never run here.
- `docs/deploy.md`: the M5 runbook — step 1 (deploy alongside Ido: image, BBS branch contents, Authentik, Caddy, checks), the trial-import option, step 3 (the migration: final Ido backup, stop `stacks/ido`, copy the DB dir, `iwilldo-server import-wbd`, T4 comparison, switch Claude Code: `iwilldo.nix`, the `iwilldo-tasks` skill and `iwilldo-api` drafted as text), step 4 (retire Ido), rollback; every outward action marked **[APPROVAL]**.
- `docs/install.md`: installing each client (Android APK via Obtainium, iOS via SideStore once the SDK exists, the desktop flake package + `hm-module.nix`), signing in, adding the partner, Tailscale/Headscale prerequisites.
- Drafts of the Claude Code switch for M5 step 3 as text under `deploy/claude-code/`: the `iwilldo-tasks` skill (from the `ido-tasks` skill's behaviour, minus times/durations, plus `placement`), an `iwilldo-api` helper equivalent, and the MCP server entry (`iwilldo`, `https://iwilldo.svc.idanreed.com/api/mcp`).

## Verify

T1 green (nixfmt/statix/deadnix if you add nix; `yamllint`/`actionlint` from nix if you add them to a devshell via `nix shell`, not the flake). Report what each draft assumes that must be confirmed at M5 (`[CONFIRM]` markers in the docs).
