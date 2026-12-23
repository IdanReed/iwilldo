# iwilldo-server

The sync server, the management API the apps' Settings use, and the home of Claude Code's MCP and the `ido-api` REST subset (PLAN.md §1–§4, ADR 0002 §Sync protocol, ADR 0003 §Server). One binary, `iwilldo-server`, built by `nix/server.nix` and shipped as a shell-less OCI image.

| Crate / path | Role |
|---|---|
| `iwilldo-store` | `ServerStore`: users, spaces, members, invites, agents and token hashes, per-space change logs, server and dataset ids (`docs/sync.md`) |
| `iwilldo-server` (`crates/server`) | axum: `/api/v1/sync`, `/api/v1/events`, the management API, `/api/health` (B2); `/api/mcp` and the REST subset (B3, `src/mcp`, `src/rest`, `docs/mcp.md`, `docs/rest.md`); admin CLI; the trash purge job |
| `iwilldo-dev-oidc` (`crates/dev-oidc`) | Test OIDC issuer mirroring Authentik (library + `dev-oidc` binary), [below](#dev-oidc) |

## Running it locally

```sh
nix run .#server-dev
```

This starts `dev-oidc` on `127.0.0.1:10313` and the server on `127.0.0.1:10312` with a temporary data directory, then prints a token for `alice` and ready-to-paste `curl` commands. `IWILLDO_DEV_PORT`, `IWILLDO_DEV_OIDC_PORT` and `IWILLDO_TZ` override the defaults. Ctrl-C stops both and deletes the directory.

By hand, from the devshell:

```sh
cargo run -p iwilldo-dev-oidc -- serve --key /tmp/dev-oidc.json &
IWILLDO_DATA_DIR=/tmp/iwd IWILLDO_LISTEN=127.0.0.1:10312 \
IWILLDO_OIDC_ISSUER=http://127.0.0.1:10313/application/o/iwilldo/ \
IWILLDO_OIDC_AUDIENCE=iwilldo cargo run -p iwilldo-server
cargo run -p iwilldo-dev-oidc -- mint --key /tmp/dev-oidc.json --sub alice
```

## Configuration

Everything comes from the environment; `serve --listen ADDR --data-dir DIR --tz ZONE` override the matching variables. Empty values count as unset. A bad value stops the server at startup with the variable's name (exit code 2).

| Variable | Default | Meaning |
|---|---|---|
| `IWILLDO_OIDC_ISSUER` | **required** | Exact `iss` of accepted tokens: `https://auth.idanreed.com/application/o/iwilldo/` (trailing slash included). |
| `IWILLDO_OIDC_AUDIENCE` | **required** | Accepted client ids, comma-separated (`iwilldo`). `aud` must contain one and `azp` must be one. |
| `IWILLDO_OIDC_JWKS_URL` | discovered | JWKS location. Unset: `jwks_uri` from `<issuer>/.well-known/openid-configuration`, read once. |
| `IWILLDO_DATA_DIR` | `/data` | Holds `iwilldo.db` (created and migrated on start). The admin commands use it too. |
| `IWILLDO_LISTEN` | `0.0.0.0:8080` | Listen address; also where `healthcheck` probes. |
| `IWILLDO_TZ` | `UTC` | The users' IANA zone: "today" for server-side writes (recurring generation, MCP, REST) and `import-wbd`'s dates (ADR 0002 §Dates). Not `TZ`: the container's zone isn't the users'. The tz database is compiled in. |
| `IWILLDO_MAX_BODY_BYTES` | `16777216` (16 MiB) | Largest request body of sync and the management API; larger is `413`. `/api/mcp` and the REST subset take at most 1 MiB, or this if lower ([Limits](#limits)). |
| `IWILLDO_RATE_LIMIT` | `300` | Requests per minute per client address (before authentication) and per authenticated caller; `off` turns it off ([Limits](#limits)). |
| `IWILLDO_TRUSTED_PROXIES` | none | Addresses or CIDR ranges (comma-separated) whose `X-Forwarded-For` names the client, for the rate limit. Behind Caddy: Caddy's address, e.g. its Docker network (`172.16.0.0/12`). Unset, the header is ignored and Caddy counts as one client. |
| `IWILLDO_MAX_EVENT_STREAMS` | `8` | Concurrent `/api/v1/events` streams per user; one more is `429`. |
| `IWILLDO_HEADER_TIMEOUT_SECS` | `30` | Once a request's first byte arrives, its head (request line and headers) must be complete within this. |
| `IWILLDO_BODY_TIMEOUT_SECS` | `60` | A request's body must arrive in full within this of its head, else `408` and the connection closes. |
| `IWILLDO_IDLE_TIMEOUT_SECS` | `180` | A connection with no request in flight (a new one too) is closed when no next request starts within this. Longer than Caddy's (2 min) and reqwest's (90 s) idle connections, so clients close theirs first. |
| `IWILLDO_JWT_LEEWAY_SECS` | `60` | Clock skew tolerated on `exp`/`nbf`. |
| `IWILLDO_JWKS_REFRESH_COOLDOWN_SECS` | `30` | Minimum time between JWKS fetches caused by an unknown `kid` (or a failed fetch). |
| `IWILLDO_JWKS_TTL_SECS` | `3600` | Cached keys are refetched lazily after this long. |
| `IWILLDO_PURGE_INTERVAL_SECS` | `900` | How often the trash purge runs. |
| `IWILLDO_SSE_KEEPALIVE_SECS` | `15` | Keep-alive comments on `/api/v1/events`. |
| `RUST_LOG` | `info` | tracing filter, e.g. `iwilldo_server=debug`. Logs go to **stderr**. |
| `IWILLDO_LOG_FORMAT` | `text` | `json`: one object per line, fields flattened (for Loki). |
| `IWILLDO_LOG_COLOR` | `auto` | Colour only on a terminal without `NO_COLOR`; `always`/`never` override. JSON is never coloured. |

## HTTP API

| Method, path | Auth | Body → answer |
|---|---|---|
| `GET /api/health` | none | `{"ok":true}` while the database answers, else 503 `{"ok":false}` |
| `POST /api/v1/sync` | user | `SyncRequest` → `SyncResponse` |
| `GET /api/v1/events` | user | SSE stream of `EventHint`s |
| `GET /api/v1/me` | user | `Me` |
| `PUT /api/v1/me/profile` | user | `ProfileBody` → `Me` |
| `POST /api/v1/spaces` | user | `SpaceNameBody` → `SpaceInfo` (201) |
| `PATCH /api/v1/spaces/{space}` | owner | `SpaceNameBody` → `SpaceInfo` |
| `DELETE /api/v1/spaces/{space}` | owner | 204 |
| `GET /api/v1/spaces/{space}/invites` | member | `[Invite]` |
| `POST /api/v1/spaces/{space}/invites` | owner | `InviteBody` → `Invite` (201) |
| `DELETE /api/v1/spaces/{space}/invites/{username}` | owner | 204 |
| `DELETE /api/v1/spaces/{space}/members/{user}` | owner | 204 |
| `GET /api/v1/agents` | user | `[Agent]` (the caller's live agents) |
| `POST /api/v1/agents` | user | `AgentBody` → `NewAgent` (201; the token is shown once) |
| `DELETE /api/v1/agents/{agent}` | user | 204 |
| `POST /api/mcp`, `GET /api/v1/spaces`, … | user or agent | B3: `docs/mcp.md`, `docs/rest.md` |

The wire types are in `crates/sync/src/lib.rs` (sync) and `crates/sync/src/api.rs` (the rest). "User" is an OIDC access token; agent tokens are refused with 401 everywhere but MCP and the REST subset (PLAN §4). Any other path is the fork's 404 `{"error":"Not found"}`.

### Errors

`{"code": <code>, "message": <text>}`; a 401 also carries `WWW-Authenticate: Bearer realm="iwilldo", error="invalid_token"`.

| Status | `code` | When |
|---|---|---|
| 400 | `invalid_body` | Not JSON or not the expected shape; sync: missing `api_version` |
| 400 | `unsupported_api_version` | Sync: `api_version` ≠ 1 (read before the shape, so a future version still gets this) |
| 400 | `clock_drift` | Sync: a change is stamped more than a day ahead of the server's clock (nothing is applied). The body also carries `server_time` (Unix ms): the device re-stamps its unsynced changes from it and sends them again (`docs/sync.md`, review M1 #2) |
| 400 | `invalid_change` | Sync: some change fails `Change::validate` (nothing is applied); a server-side write the bounds refuse |
| 400 | `bad_request` | An empty or overlong name, or one with a control character or line break; a bad colour, a path id that isn't a UUID; a domain `Invalid` error |
| 401 | `unauthorized` | No or malformed bearer, bad signature, wrong `iss`/`aud`/`azp`, expired, unknown key, an ID token, an unknown or revoked agent token, an agent token on a user-only route |
| 403 | `forbidden` | Not a member of the space (or no such space); an owner-only action by a member |
| 404 | `not_found` | No such invite, member, agent (of the caller) or user; a domain `NotFound` error |
| 409 | `conflict` | Inviting a member; removing the owner; a domain `Conflict` error |
| 408 | `request_timeout` | The body didn't arrive within `IWILLDO_BODY_TIMEOUT_SECS` (every route; the connection closes) |
| 413 | `payload_too_large` | Body over `IWILLDO_MAX_BODY_BYTES` (MCP and REST: over 1 MiB, with the fork's bodies, below) |
| 429 | — | The fork's body, on every route: `{"statusCode":429,"error":"Too Many Requests","message":"Rate limit exceeded, retry in 37 seconds"}` with `x-ratelimit-limit`, `x-ratelimit-remaining`, `x-ratelimit-reset` and `retry-after` ([Limits](#limits)); a user's ninth event stream: the same body with `"message":"Too many event streams: at most 8 per user"` |
| 500 | `internal` | Database failure (logged) |
| 503 | `auth_unavailable` | The JWKS can't be fetched and no cached key applies: retry, don't sign out. The message is always `identity provider unavailable`; the JWKS URL and the error go to the log (review S1 #7) |

### `POST /api/v1/sync`

ADR 0002 §Sync protocol; the store does the work (`ServerStore::sync`, `docs/sync.md`). Order of checks: bearer (before the body is read) → body size → `api_version` → shape → a stamp more than a day ahead (`clock_drift`, with `server_time`) → every change's `Change::validate(now)` → one store transaction. The response covers every space the caller is a member of (from 0 when not asked for), marks requested spaces they aren't in as `forbidden` (nothing applied there), and carries `memberships`, `profiles` (everyone sharing a space with the caller, former members included) and `agents`. Every space the request pushed to gets an SSE hint with its new `seq`.

**A cursor past a space's log end** (`docs/sync.md` §When the server id changes) means the log went back (a restore), so the server id rotates and every device re-sends its data. Any member can send one for their own space, so the rule rotates **at most once an hour per open database** (`ServerStore::sync_outcome`, `PAST_END_ROTATION_INTERVAL_MS`); within the hour such a request is answered from 0 without rotating, as for a foreign server id. The throttle lives in memory: a restore always reopens the database, so the first such request after one always rotates. Every trigger is logged at `warn` with the user and the spaces, rotated or not. A member can still force one rotation an hour: it costs every device one re-send of its data, and loses nothing (review S1 #2).

### `GET /api/v1/events`

Server-Sent Events, one `data: {"space": "<uuid>", "seq": N}` per change to a space the caller is a member of **at that moment** (membership is checked per hint, so a removed member stops hearing at once). On connect, and after a listener falls behind the broadcast, the stream sends every space at its current `seq`; clients sync when a hint's `seq` is past their cursor (ADR 0003 §Sync). Every write feeds it: device syncs, MCP/REST writes, recurring generation, the purge, space creation. Keep-alive comments every `IWILLDO_SSE_KEEPALIVE_SECS`. The stream ends when its access token expires (plus the leeway) and when the server stops; clients reconnect with a fresh token, as the core does after every refresh. A user has at most `IWILLDO_MAX_EVENT_STREAMS` (8) streams open; one more is `429` until one closes (a client that went away frees its place at the next keep-alive). The idle and body timeouts don't apply to a stream; its token's expiry bounds it.

### Management API

- **Users** are upserted from the token's `sub`, `preferred_username` and `email` on every authenticated request; a new user's name defaults to the email's local part. Pending invites for the username bind then.
- **Profile**: the name others see (trimmed, non-empty, ≤ 1 KiB) and a colour (a project preset key or `#rrggbb`, or `null`). Other members get it through sync.
- **Spaces**: creating one writes its inbox (`ops::ensure_inbox`) with the server's node, so every device gets the same deterministic inbox. Renaming and deleting are the owner's; a deleted space comes back `forbidden` to its members' devices.
- **Invites** are by Authentik username and bind at that user's next request; inviting a current member is 409. Any member can list them; the owner creates and cancels.
- **Members**: the owner removes members (not themself: 409). Former members keep their profile, so assignee chips still resolve.
- **Agents**: `iwd_` + 32 random bytes in base64url; the store keeps only the SHA-256. Imported fork tokens (UUIDs) are hashed the same way, so Claude Code's token keeps working after `import-wbd`. Revoking keeps the agent's row (what it created stays named).
- **Names** (profile, space, agent, invite username) refuse control characters and line breaks with 400 `bad_request`: they reach other members' screens, Claude's MCP text and the admin's terminal (review S1 #8).

## The seam for MCP and REST

`crates/server/src/lib.rs`. B3's handlers authenticate with `authenticate(state, headers, Accept::UserOrAgent)` (which also counts the caller against their rate limit, [Limits](#limits)) and touch spaces only through:

- `spaces_of(state, caller)`: the caller's spaces (`SpaceInfo`: id, name, members), without reading their data.
- `read_space(state, caller, space)` → the space's `SpaceData`, with `name`, `members`, and the `profiles` and `agents` of the space's members and of everyone its rows name (assignees, default assignees, creators). It returns a `SpaceRead`: the data, with the space's search index, built on the first search. The server holds the last eight spaces it served, materialised (`space::Held`); each use first takes over the log past what is held, so it doesn't matter who wrote, and a changed server or dataset id loads the space afresh (docs/perf.md).
- `write_space(state, caller, space, op)`: runs a domain operation on the current data and applies its writes. The `Ctx` has `now_ms`, `today` in `IWILLDO_TZ`, the caller as actor (`Creator { user, agent }`), and uuidv7 ids from the server clock and OS randomness. All the writes get **one HLC tick** on the server's node, newer than every register the space holds, so a server edit always wins over what it read. The tick comes from **that space's clock** (one `HlcClock` per space, created from its newest stamp): a member's accepted clock skew (up to a day, hlc-2) moves server writes in their own spaces only, never in a space they aren't in (review S1 #5). They must pass `Change::validate` (else 400 `invalid_change`, nothing applied); an operation's `DomainError` becomes 404/400/409 with its message; an operation that returns no writes writes nothing. Generated instances must not be returned as writes (they need `Hlc::generated` stamps): generation is the upkeep's.
- `now(state)` → `(Unix ms, today in IWILLDO_TZ)`.

Both run on a blocking thread with the store locked, so a read-modify-write is atomic with respect to every other request. Both are 403 for a non-member.

**Upkeep** before every `read_space`/`write_space` (in one store transaction each):
- the inbox, if it's missing (a new or reset dataset, an import without one);
- at most once a minute per space (the fork's throttle): due recurring instances (`recurrence::generate_due` in `IWILLDO_TZ`; instances stamped `Hlc::generated(date)`, checkpoints with a tick) and the 30-day trash purge.

## Jobs

- **Trash purge**, every `IWILLDO_PURGE_INTERVAL_SECS` (15 min): `ops::purge_expired` (trashed more than 30 days ago, strictly) in every space the database holds (`ServerStore::space_ids`), written with the server's node; devices receive the tombstones like any change. The upkeep above purges a space before MCP/REST reads too.
- **Recurring generation** needs no job: devices generate on their own, and the upkeep generates before MCP/REST access.
- **Server identity**: `begin_serving` at start (a database not stopped cleanly, or a restored copy of a running one, gets a new server id; the log says so), `end_serving` on a clean stop (SIGTERM, SIGINT).

## Admin CLI

`iwilldo-server [command]` (clap; `--help` on each). The data directory is `--data-dir` or `IWILLDO_DATA_DIR`. Exit codes: 0 ok, 1 failed, 2 usage (including a missing database: the commands refuse to create an empty one, except `import-wbd`).

| Command | What it does |
|---|---|
| `serve` (default) | Runs the server. |
| `healthcheck [ADDR]` | Exits 0 iff `GET /api/health` answers 200 (`ADDR` defaults to `IWILLDO_LISTEN`; a wildcard probes loopback). The image's healthcheck. |
| `import-wbd <db-dir> --archive <dir> [--tz ZONE]` | The migration (PLAN §3, `docs/migration.md`): reads the fork's storage dump, writes the legacy archive to `<dir>` (absent or empty; if that fails nothing is imported), then replaces **everything** with the import under a new dataset id, stamped with this server's node. Prints the import report. `--tz` defaults to `IWILLDO_TZ`. Run it with the server stopped. |
| `reset-dataset` | Empties every space under a new dataset id (users, spaces, members and agents stay) and writes each space's inbox again at once. Devices export their unsynced edits, discard their replicas and pull again without re-sending. |
| `rotate-server-id` | A new server id: devices re-send their whole state. After restoring the database from a copy taken while the server was stopped. |
| `agent create --user <username> <name>` | A new agent token for a user (their Authentik username, or their id from `GET /api/v1/me`), printed once. |
| `agent list --user <username>` | `id`, name, created (Unix ms), `live`/`revoked`. |
| `agent revoke <agent-id>` | Its tokens stop working at once. |

In the container the arguments go to the entrypoint: `docker compose run --rm iwilldo agent list --user …` (stop the service first for `import-wbd`, `reset-dataset` and `rotate-server-id`). There is no shell.

What the CLI prints from the database is escaped: control characters in names come out as `\u{1b}`, `\n`, `\t` (`cli::printable`), and nothing else it prints reaches the terminal with a control character other than a line break or tab (`cli::terminal_safe`, the import report included). `agent create` refuses a name with one (exit 2), as the API does (review S1 #8).

## Data at rest

The database, its `-wal` and `-shm` files and `backup_to`'s copies are owner-only (0600): `ServerStore::open` creates the file with that mode before SQLite opens it (SQLite gives its WAL files the database's mode) and takes group and other access away from an existing database or leftover WAL file. `serve` and `import-wbd` create a missing data directory 0700 and warn when an existing one is open to other users; the image's `/data` is 0700. `import-wbd`'s legacy archive is 0700 directories and 0600 files (review S1 #6).

## Limits

Review S1 #1, #3 and #4. The values are in [Configuration](#configuration).

- **Bodies before authentication.** `/api/mcp` and the REST subset keep the fork's check order (the body parser's 400 and 415 come before the 401, and REST validates a body before answering 401), but before the caller is authenticated a body is only **checked** (`serde::de::IgnoredAny`: the same errors and depth limit, nothing allocated per element). It becomes a JSON tree only after authentication. REST's validation of an unauthenticated body reads a shallow copy (`rest::validate::parse_shallow`: arrays and objects below the second level kept empty, of their type), which gives the same answer because no REST body schema looks deeper or into an array. A body that passes the syntax check but doesn't parse (invalid UTF-8 or a lone surrogate inside a string) is still the body parser's 400 for an authenticated caller; without a token it now gets the 401 (the fork, which decodes such text leniently, answers 401 too). `tests/memory.rs` holds an unauthenticated 1 MiB `[0,0,…]` under a few MiB of peak memory (it was ~16 times the body).
- **Body limits.** `/api/mcp` and the REST subset take at most 1 MiB (`config::MAX_MCP_REST_BODY_BYTES`, about a hundred times the largest legal tool call), answering a larger body with the fork's 413: MCP `{"statusCode":413,"code":"FST_ERR_CTP_BODY_TOO_LARGE","error":"Payload Too Large","message":"Request body is too large"}`, REST `{"code":"BAD_REQUEST","message":"Request body is too large"}`. Sync, which authenticates before it reads a byte of the body, and the management API keep `IWILLDO_MAX_BODY_BYTES` (16 MiB).
- **Timeouts** (`src/serve.rs`: the server runs hyper with a timer instead of `axum::serve`, which sets none). A request's head must be complete within `IWILLDO_HEADER_TIMEOUT_SECS` of its first byte; its body within `IWILLDO_BODY_TIMEOUT_SECS` of its head (else 408 `request_timeout` and the connection closes); a connection with no request in flight is closed when no next request starts within `IWILLDO_IDLE_TIMEOUT_SECS`. hyper's own header timer (from the moment a connection waits for a request) backs them up at header + idle. An event stream is a request in flight with no body, so only its token's expiry ends it.
- **Rate limits**, fixed one-minute windows as the fork's `@fastify/rate-limit`:
  - per **client address**, `IWILLDO_RATE_LIMIT` (300) requests a minute, counted as each request arrives, before its body is read or its token checked: over it, 429 at once, on every route, `/api/health` included (as the fork). A request that then authenticates is given back to its address, so signed-in users never share one budget because they share an address; rejected tokens and unauthenticated requests spend it.
  - per **authenticated caller** (a user, or an agent apart from its user), the same number, counted where the caller is authenticated: over it, the same 429 on every surface (sync, management API, events, MCP, REST).
  - the client address is the TCP peer's. Only when the peer is in `IWILLDO_TRUSTED_PROXIES` does `X-Forwarded-For` count: the last address in it that isn't a trusted proxy (Caddy replaces the header for untrusted clients and appends to it). IPv6 addresses count whole (the fork groups them by /64; on a Headscale tailnet the nodes' addresses share their /64).
  - `IWILLDO_RATE_LIMIT=off` turns both off (T4 does, as its fork container runs with `WBD_RATE_LIMIT_ENABLED=false`). At most 65,536 addresses and callers are tracked; past that, finished windows are dropped first, then all (the limit fails open rather than grow). The first refusal of a window is logged at `warn`.
- **Event streams**: at most `IWILLDO_MAX_EVENT_STREAMS` (8) per user at once; one more is 429.
- **Server id rotation** by a cursor past the log end: at most once an hour ([sync](#post-apiv1sync)).

Behind Caddy, set `IWILLDO_TRUSTED_PROXIES` to Caddy's address (or its Docker network); without it every request counts against Caddy's address (still per caller once authenticated). Caddy's own `timeouts` and `request_body` limits are no longer needed, though they don't hurt.

## Auth model

- **Bearer JWTs from Authentik** (Idid's verifier). Accepted algorithms: `RS256/384/512`, `ES256/384`, matching the published key; no `none`, no HMAC (no algorithm confusion). Required: `exp`, `iss` (exact), `aud` (contains an accepted client id), non-empty `sub`, `azp` (an accepted client id) and `scope` (any value); `nbf` honoured.
- **Only access tokens.** Authentik's ID token has the same key, `iss` and `aud`, but only access tokens carry `azp`, `uid` and `scope` (`IDToken.to_access_token`), so `azp` + `scope` are required and `uid` isn't.
- **JWKS cache**: fetched on first use, kept for `IWILLDO_JWKS_TTL_SECS`; an unknown `kid` triggers one refetch per cooldown (a key rotation in Authentik is picked up on its first token); during an IdP outage cached keys keep working, and a token with no usable key gets 503.
- **Agent tokens** are opaque bearers without dots (a JWT always has two), looked up by SHA-256 and accepted only by `Accept::UserOrAgent` (MCP, REST). The seam's `Caller::Agent` carries the agent and the user it acts for.
- **The desktop** signs in on a loopback redirect (`http://127.0.0.1:<port>/callback`); the Authentik application needs that as a regex redirect next to `com.idanreed.iwilldo:/oauth2redirect` (PLAN §4). dev-oidc allows the same pattern.

## Image

`nix build .#server-image` produces `ghcr.io/idanreed/iwilldo-server:0.1.0`, a `dockerTools.buildLayeredImage` tarball. Nothing here pushes it (M5, with approval).

- Entrypoint `iwilldo-server`, user `1000:1000`, workdir and volume `/data` (owned by 1000, mode 0700), `/tmp` 1777, port `8080/tcp`; no shell, no curl.
- Env `IWILLDO_DATA_DIR=/data`, `IWILLDO_LISTEN=0.0.0.0:8080`; compose sets `IWILLDO_OIDC_ISSUER`, `IWILLDO_OIDC_AUDIENCE`, `IWILLDO_TZ`.
- Healthcheck: `iwilldo-server healthcheck` every 30 s.
- TLS roots (rustls + webpki) and the tz database (chrono-tz) are compiled in.
- `checks.server-image` builds it in T1, and `checks.server-image-data` reads its layers: `/data` is `drwx------ 1000/1000`. `checks.server-smoke` runs the release binaries in the sandbox: dev-oidc issues, the server creates a space with its inbox and syncs it, an agent token is minted and refused on sync, unauthenticated and unknown requests are refused, the data directory is 0700 and the database files 0600, `healthcheck` passes, and after a clean stop the admin CLI works on the database.

## Tests

`crates/server/tests/` run the real server in process on a temp data dir, with an in-process dev-oidc, a manual clock (`ManualClock`) and devices on real `DeviceStore`s:

| File | What |
|---|---|
| `auth.rs` | Health and `healthcheck`; user upsert; missing/malformed credentials on every user route; claims (audience, issuer, expired, `nbf`, `sub`, `exp`, leeway); ID tokens; several client ids; forged tokens (foreign key, swapped payload, `none`, HS256 confusion, wrong key type); JWKS discovery, refetch on unknown `kid`, rate limit, outage, 503; agent tokens accepted by the seam and refused on every B2 route, then revoked; the fork's 404 |
| `sync.rs` | Two devices converge; memberships/profiles/agents; invalid changes reject the request; version and shape; 413; foreign spaces `forbidden`; a dataset reset seen by a device (export, discard, no re-send); an unclean restart rotates the server id and the device re-sends |
| `manage.rs` | Me and profile; spaces with their inbox, owner checks, deletion seen by a member's device; invites binding, conflicts, cancelling, escaped usernames; removing members; agents; **isolation**: a non-member can neither read nor write through sync, the management API, the seam or events |
| `events.rs` | Hints after device pushes and server writes to every member, the current heads on connect, nothing for a pull; a removed member stops hearing; the stream ends on stop and at token expiry; keep-alives |
| `seam.rs` | Server stamps (node, newer than a device ahead of time), creators with agents, all or nothing (domain errors, bounds), `now`; generation once a minute with `Hlc::generated` stamps and the project default assignee; the inbox restored; the purge job (30 days strict) and its interval |
| `cli.rs` | The binary: help and version, missing databases, `rotate-server-id`, `reset-dataset`, `agent create/list/revoke`, `import-wbd` on `fixtures/wbd/m1-shared` (report, archive, new dataset, the fork's agent tokens still valid, a non-empty archive refused before anything is replaced), `serve`'s required config, `healthcheck` |
| `security.rs` | The M4 security review's scenarios, inverted (`docs/reviews/m4-security.md`): bodies checked before auth and parsed after, with the fork's answers (#1); MCP and REST bodies limited to 1 MiB, sync not (#1); a member rotates the server id at most once an hour (#2); a space's clock skew stays in it, and its control (#5); owner-only database, data directory and legacy archive (#6); a 503 that names nothing (#7); names without control characters, and the CLI's escaping (#8) |
| `memory.rs` | #1 measured: an unauthenticated 1 MiB body (`[0,0,…]`, MCP and REST, one and eight at once) costs about its size in peak RSS, not a JSON tree. One test per binary: it reads the process's `VmHWM` |
| `timeouts.rs` | #3 with short timeouts: 200 half-sent heads closed at the header timeout, a slow head cut from its first byte, idle connections (new and kept alive) closed at the idle timeout, a stalled body 408 (and the user-only routes' 401 before their body), a slow body within the timeout served, an event stream outliving them all |
| `limits.rs` | #4: of 1,000 unauthenticated MCP posts and 1,000 health probes the first 300 are answered and the rest get the fork's 429; authenticated requests count per user and per agent, not per address, on every surface; rejected tokens spend the address's budget until its window ends; `X-Forwarded-For` only from a trusted proxy; `off`; at most 8 event streams per user |

## dev-oidc

A local stand-in for Authentik (`crates/dev-oidc`, copied from Idid; its `docs/dev-oidc.md` is the long version). It publishes Authentik's discovery document and JWKS at `http://<host>/application/o/iwilldo/`, signs tokens with Authentik's claims, and runs the native login: **Authorization Code + PKCE**, then **rotating refresh tokens**.

```sh
nix run .#dev-oidc -- serve --port 10313                    # alice is signed in
nix run .#dev-oidc -- serve --port 10313 --user alice --user bob:bob@home.lan --picker
nix run .#dev-oidc -- mint --key /tmp/k.json --sub alice     # needs serve --key /tmp/k.json
```

- Client id and slug `iwilldo`; redirects: `com.idanreed.iwilldo:/oauth2redirect` (exact, `--redirect-uri` replaces it) and the desktop's loopback `http://127.0.0.1:<any port>/callback` (`--no-loopback` turns that off). Access tokens live 300 s (`--access-token-ttl`), refresh tokens 30 days, rotated on every refresh.
- `login_hint=<username>` signs anyone in without a page; otherwise the first `--user` is signed in, or `--picker` shows a user picker.
- In process: `iwilldo_dev_oidc::spawn(Alg::RS256)` serves a fresh issuer on a free port; `issuer.mint(&TokenSpec::new(sub)…)` makes any token a test needs (wrong audience, expired, ID token, …).
- An Android emulator reaches the host as `10.0.2.2`: either `adb reverse tcp:10313 tcp:10313` (and 10312) and use `127.0.0.1`, or `--issuer http://10.0.2.2:10313/application/o/iwilldo/` with the server's `IWILLDO_OIDC_ISSUER` set to the same and `IWILLDO_OIDC_JWKS_URL=http://127.0.0.1:10313/application/o/iwilldo/jwks/`.
