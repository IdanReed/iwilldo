# M4 S1: security review of the server

- **Scope:** `crates/server` (B2's routes, auth, the seam, `mcp/`, `rest/`, the CLI, jobs), `ServerStore` in `crates/store`, `crates/dev-oidc` as the tests use it, and the OCI image in `nix/server.nix`, on `main` at `2259e19`. There are no `deploy/` drafts yet. File:line references are to that commit; the F2 fix round is changing `crates/server` in parallel.
- **Method:**
  - I read the code against PLAN §4, ADR 0002/0003, `docs/{server,mcp,rest,sync}.md` and the fork's `docs/fork/{rest,mcp}.md`. The `security-review` skill can't run in this checkout (it diffs against `origin/HEAD`, which doesn't exist), so this is a whole-code review.
  - Every finding was reproduced by a scratch test on a throwaway worktree of `main`, against the real server in process with an in-process dev-oidc, temp stores and loopback only. Each finding names its test and what it showed. Nothing contacted a live system.
  - M1 and M2 findings (`docs/reviews/m1.md`, `m2.md`) are not repeated.
- **Result:** 8 findings: no critical or high, 1 medium, 5 low, 2 info.

| # | Severity | Area | Finding |
|---|---|---|---|
| 1 | medium | MCP + REST (unauthenticated input) | Bodies of up to 16 MiB are parsed into a `serde_json::Value` tree **before** the bearer is checked. That costs about 270 MiB of heap per unauthenticated request, and 8 in parallel peaked at about 1 GiB. |
| 2 | low | sync identity × users | Any signed-in user can rotate the server id for everyone at will, with a cursor past their own space's log end. Every device of every user then re-sends its whole replica. |
| 3 | low | HTTP serving | There are no header-read, body-read or idle timeouts: hyper's 30 s default is off because `axum::serve` sets no timer. Half-sent requests hold their connections forever. |
| 4 | low | abuse limits | There is no rate limiting anywhere. The fork had 300 requests per minute per IP on every route, and no deviation records dropping it. Nothing caps a user's concurrent event streams either. |
| 5 | low | HLC × space isolation | The server's single HLC carries one member's accepted clock skew (up to a day) into server writes in **every** space. Those writes then beat later device edits there. |
| 6 | low | data at rest | `iwilldo.db`, its `-wal`/`-shm` and `import-wbd`'s legacy archive are created world-readable (0644), in a 0755 `/data`. |
| 7 | info | auth errors | The 503 `auth_unavailable` body tells unauthenticated callers the JWKS URL and the fetch error. |
| 8 | info | input | Names (profile, space, agent, invite username) accept control characters and line breaks. `iwilldo-server agent list` prints agent names raw to the admin's terminal. |

---

## 1. Unauthenticated bodies are parsed into a JSON tree before auth (medium)

**Where:**
- `crates/server/src/mcp/mod.rs:57–62`: the MCP endpoint takes the whole body as `Bytes`, up to the router-wide 16 MiB (`lib.rs:537–543`, `config.rs:15`).
- `crates/server/src/mcp/transport.rs:473–478`: `post` runs `parse_body` first. That is `serde_json::from_slice` into a `Value` at `:132`. `backend.authenticate` runs only after it.
- `crates/server/src/rest/mod.rs:339–348` with `rest/validate.rs:70`: the move and schedule routes do the same. The body becomes a `Value`, then the caller is authenticated.
- The order is deliberate. It reproduces the fork's pipeline (Fastify's body parser runs before the route's bearer check, `docs/fork/mcp.md:34`), so a bad body without a token answers 400, as in the fork. B2's own routes authenticate in `FromRequestParts` before the body is read (`http.rs:107–116`).

**Failure scenario:**
- A `serde_json::Value` is 32 bytes. A body of `[0,0,0,…]` holds one element per 2 bytes, so 16 MiB becomes about 8.4 M values (268 MiB), plus `Vec` growth.
- Anyone who can reach the server (a tailnet peer through Caddy, or anything that reaches `:8080`) can send that to `/api/mcp` with no `Authorization` header. The server builds the whole tree, then answers 401.
- A handful of parallel requests exhausts the host's memory. An OOM kill is an unclean stop, so on restart `begin_serving` rotates the server id. Every device then re-sends its whole state, the same cost as #2.
- The fork had the same order with a 100 MB limit, but behind its global per-IP rate limit (#4). IWillDo has no rate limit.

**Verified:** scratch test `unauthenticated_json_is_parsed_into_a_value_tree_before_auth`, measuring the process's peak RSS (`VmHWM`, reset through `/proc/self/clear_refs`) around each request. The ranges cover three runs (debug build; a `Value` is 32 bytes in release too):

| Request (no token, ~16 MiB) | Status | Peak RSS delta |
|---|---|---|
| `/api/mcp`, one JSON string (control: client and server buffers only) | 401 | 31 MiB |
| `/api/mcp`, `[0,0,…]` | 401 | 286–287 MiB |
| REST `POST /api/v1/spaces/{s}/tasks/{t}/move`, `[0,0,…]` | 400 (validation before 401, the fork's order) | 261–293 MiB |
| `/api/v1/sync`, `[0,0,…]` (auth before the body) | 401, or the connection closed before the body was read | 0 MiB |
| 8 × `/api/mcp`, `[0,0,…]`, in parallel | 8 × 401 | 1,074–1,240 MiB in 2–9 s |

**Fix:**
- Keep the fork's check order, but don't build the tree before auth:
  - before authenticating, check the syntax only, with `serde_json::from_slice::<serde::de::IgnoredAny>`. It allocates nothing per element, has the same depth limit and gives the same 400s;
  - authenticate;
  - only then parse into `Value`.

  Status codes and bodies stay byte-for-byte the same, so T4 is unaffected.
- Give `mcp::router` and `rest::router` their own `DefaultBodyLimit`. 1 MiB is about 100 times the largest legal tool call (10,000 elements). Keep 16 MiB for `/api/v1/sync`, which authenticates first.
- Invert the scratch test into a regression test: an unauthenticated request of the maximum size stays under a small peak-RSS bound.

## 2. Any user can rotate the server id for every user (low)

**Where:** `crates/store/src/server.rs:720–731` and `:749–751`. If a requested member space's cursor is past its log end, and the request names the current server and dataset ids, the request's transaction rotates the server id. This is the "cursor past the end" rule (`docs/sync.md` §When the server id changes, from Idid's single-user ADR 0004 Amendment 1). Its consequence is server-wide: the server id is one per database.

**Failure scenario:**
- Alice (or a buggy client, or anyone holding one of her 5-minute access tokens) posts `{"server_id": <current>, "dataset_id": <current>, "spaces": [{"space": <her own space>, "cursor": 18446744073709551615}]}`.
- The server rotates. At its next sync, every device of **every** user sees a new server id. Each one resets its cursors, re-queues every register of every space, re-sends it in 500-change rounds and pulls everything from 0 (`DeviceStore::apply_response`).
- With migrated data (thousands of tasks with about ten registers each), every rotation costs each device tens of thousands of re-sent changes. The server merges all of them as `Lost` under its single store lock.
- In a loop, this is a sustained denial of service for all users, and a battery and data drain on the phones. It is also invisible: nothing logs who triggered it.

**Verified:** scratch test `any_user_rotates_the_server_id_for_everyone`. Alice and Bob each own a space, and Bob's device holds 50 tasks. Three times in a row, Alice's request rotated the server id (`c7e7…` → `6975…` → `b8b3…` → `0898…`). Each time, Bob's next sync had `server_changed` and re-queued 208 changes.

**Fix (pick one):**
- Don't let one request rotate for everyone. Answer a past-end request from 0 without rotating (as for a foreign server id), and log a warning with the user. Real restores are covered by `begin_serving` (an unclean stop, or an online backup) and by `rotate-server-id` (a cold restore), which `docs/server.md` already prescribes.
- Or keep the safety net but bound it: rotate at most once per N minutes server-wide, log at `warn` with the user, and count it in a metric.
- Either way, invert the scratch test.

## 3. No header, body or idle timeouts (low)

**Where:**
- `crates/server/src/lib.rs:650–656`: `axum::serve(listener, app)`.
- axum 0.8.9's `serve` builds `hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())` with no timer (`axum/src/serve/mod.rs:391`). hyper 1.13 therefore drops its default 30 s `header_read_timeout` ("timeout `header_read_timeout` has default, but no timer set", `hyper/src/common/time.rs:73–79`).
- Nothing bounds body reads (the `Bytes` extractors) or idle keep-alive connections.

**Failure scenario:**
- A client opens connections and sends part of a request on each, or sends one byte of a body. Every connection stays open, with its task and buffers, for as long as the client likes.
- A few thousand such sockets exhaust the container's file descriptors or memory. A stalled MCP body also holds its partly received body, up to 16 MiB (#1).
- Through Caddy, header slowloris doesn't reach the server, because Caddy reads headers before proxying. Caddy streams request bodies, though, so stalled bodies do reach it unless Caddy's `read_body` timeout is set. Direct access to `:8080` gets both.

**Verified:**
- Scratch test `a_request_whose_headers_never_finish_is_never_timed_out`: 200 connections each sent half of a `GET /api/health` header block and waited 40 s. All 200 were still open and answered 200 once finished.
- Scratch test `a_stalled_body_is_never_timed_out`: an unauthenticated MCP post sent one byte of its body and stalled for 40 s. It was still answered (401) when the rest arrived.

**Fix:**
- Serve through `hyper_util`'s `auto::Builder` with `.http1().timer(TokioTimer::new()).header_read_timeout(…)`.
- Add a request-body timeout and an idle timeout on every route but `/api/v1/events`, for example `tower_http::timeout::RequestBodyTimeoutLayer`.
- Until then, set Caddy's `timeouts { read_header … read_body … idle … }` and never publish 8080 (§Deployment checks).

## 4. No rate limiting, no cap on event streams (low)

**Where:**
- `crates/server/src/lib.rs:537–543`: no limiting layer on any route.
- `http.rs:288–311`: no per-user cap on `/api/v1/events`.
- `http.rs:353–359`: each hint costs every listener a `spawn_blocking` and the global store mutex, for its membership check.
- The fork rate-limits every route, `/api/health` included, at 300 requests per minute per IP (`docs/fork/rest.md:22`, `docs/fork/mcp.md:33`). `docs/deviations.md` has no entry for dropping that.

**Failure scenario:**
- Nothing slows a client down. Brute force is moot, because agent tokens carry 256 bits and the fork's imported ones 122. But every unauthenticated request still gets its full cost, and #1 and #3 have no throttle in front of them.
- A signed-in user (or a client bug) can open any number of event streams. After that, each change to any space costs one blocking store round trip per stream, serialised with every other request on the store mutex.

**Verified:**
- Scratch test `nothing_is_rate_limited`: 1,000 unauthenticated MCP posts and 1,000 health probes in 0.5–1.25 s answered `{200: 1000, 401: 1000}`, with no 429.
- Scratch test `one_user_can_open_many_event_streams`: 300 concurrent streams for one user, all accepted.

**Fix:**
- Record the decision as a deviation, and choose where limiting lives:
  - in Caddy (it needs a rate-limit plugin);
  - or in process, per IP from Caddy's `X-Forwarded-For`, trusting only Caddy, and per user on authenticated routes.
- Cap event streams per user, for example at 16.
- Filter hints against a per-listener membership set, refreshed when memberships change, instead of a store query per hint.

## 5. One space's clock skew reaches server writes in every space (low)

**Where:**
- `crates/server/src/lib.rs:154` and `:223`: one `HlcClock` for the whole server.
- `crates/server/src/space.rs:64–68`: `tick` observes the written space's newest stamp into that shared clock before ticking.

**Failure scenario:**
1. A device runs 23 h fast. The server accepts stamps up to a day ahead (hlc-2). The device belongs to Alice, or to anyone with a wrong clock or a malicious client, and it pushes an edit to Alice's space A.
2. Any server write in A follows: her own agent's MCP call, a REST call, or the upkeep's generation. The server's one clock is now 23 h ahead.
3. Bob's agent renames a task in Bob's space B, which Alice isn't in. The rename is stamped 23 h ahead.
4. Bob renames the same task on his phone a little later in real time, before the phone has synced the agent's edit. The phone's edit loses, and the agent's earlier rename stays.

Until real time catches up, server writes in spaces the skewed member isn't in win against concurrent device edits. Every device that syncs those stamps carries the skew further. Within one space, the 1-day allowance is the documented design. The leak across spaces isn't.

**Verified:**
- Scratch test `one_spaces_fast_stamps_skew_server_writes_in_every_space`: the server's stamp on the rename in B was 82,799,950 ms (23 h) ahead. B's title ended as "agent, earlier", not as the phone's later "phone, later".
- Control `control_without_skew_the_later_edit_wins`: without Alice's skew, the phone's later edit wins.

**Fix:** stamp server writes per space, so that each stamp is newer than that space's newest register and the server's last stamp in that space. Either keep one clock per space (`HashMap<SpaceId, HlcClock>`), or compute the stamp from `now` and the space's `max_hlc()` alone. The server node keeps stamps unique, and order only matters within a space.

## 6. The database and the legacy archive are world-readable (low)

**Where:**
- `crates/store/src/lib.rs:451`: `Connection::open` creates the file with `0666 & ~umask`. SQLite gives `-wal`/`-shm` the main file's mode.
- `nix/server.nix:57–61`: `/data` is created with the default 0755 and owned by 1000.
- `crates/migrate/src/archive.rs:102–105`: the archive is written with `create_dir_all` and `fs::write`.

**Failure scenario:**
- With the planned bind mount (`/mnt/fast/iwilldo`, PLAN §1), any account on the host, and any other container given that directory, can read:
  - every task and every user's email (the database);
  - the fork's notes, comments and attachments (the legacy archive).
- Token hashes are SHA-256 of 256-bit, or uuidv4, secrets, so they don't help an attacker. The data itself is the exposure.

**Verified:**
- Scratch test `the_database_is_world_readable`: `iwilldo.db`, `-wal` and `-shm` are 644 after one space was created.
- Scratch test `the_legacy_archive_is_world_readable`: `import_wbd` of `fixtures/wbd/m1-shared` wrote 16 of 16 archive files world-readable, and a 644 database.
- The image check below also wrote 644 files.

**Fix:**
- Create the database file with mode 0600 before opening it; SQLite then gives the WAL files 0600 too. Or set `umask(0o077)` at the start of `serve` and of every CLI command.
- `chmod 700 data` in the image's `fakeRootCommands`.
- Write archive directories 0700 and files 0600.

## 7. The 503 body names the JWKS URL and the error (info)

**Where:**
- `crates/server/src/auth.rs:299–310`: fetch errors read `GET {url}: {error}`.
- `:285–288`: they become `AuthError::Unavailable`.
- `lib.rs:392–396`: that message is the 503 body.
- MCP passes it on as a JSON-RPC error (`transport.rs:487–489`). REST maps 503 to its generic 500.

**Failure scenario:** during an IdP outage or a JWKS misconfiguration, any client gets the configured JWKS URL and the HTTP client's error. A forged JWT header with a random `kid` is enough to trigger a fetch after the cooldown. With the default configuration, that is the public issuer's URL. With `IWILLDO_OIDC_JWKS_URL` set to an internal address, it shows internal topology.

**Verified:** scratch test `the_503_names_the_jwks_url`, with the JWKS URL pointing at a loopback port where nothing listens: `503 {"code":"auth_unavailable","message":"identity provider unavailable: GET http://127.0.0.1:9/internal/jwks/: error sending request for url (…)"}`.

**Fix:** answer a fixed "identity provider unavailable", and keep the detail in the `warn` log that's already there.

## 8. Names accept control characters; the admin CLI prints them raw (info)

**Where:**
- `crates/server/src/http.rs:143–156`: `text()` only trims and bounds length. It is used for profile names (`:412`), space names (`:441`, `:460`), agent names (`:612`) and invite usernames (`:528`).
- `crates/server/src/cli.rs:141–155`: `agent list` prints names as stored.

**Failure scenario:**
- A user names an agent `Claude\e]0;…\a\e[2J`. When the admin runs `iwilldo-server agent list` for that user, the name retitles and clears the admin's terminal. Other escape sequences can do more, depending on the terminal.
- Line breaks in space names reach MCP text that Claude reads ("Pass spaceId. This account has several spaces: <name> (<id>), …").
- The TUI is safe, because ratatui drops control characters. Task titles must already be one line (`validate_shape`).

**Verified:** scratch test `agent_names_keep_terminal_escapes`. The agent name above was accepted (201), and so was a profile name with `\e[31m` (200). `cli::agent_list` returned the raw escapes.

**Fix:**
- Refuse `char::is_control` characters, line breaks included, in `text()`, as the one-line title rule does.
- Escape non-printable characters in the CLI's output.

---

## Abuse and limits (the brief's "document")

- **Rate limiting:** none (#4).
- **Connections:** no timeouts (#3) and no connection cap.
- **Event streams:** no per-user cap (#4). Each stream holds a broadcast receiver, and each hint costs each stream a blocking store query.
- **Large syncs:** a push can carry up to 16 MiB of changes. A pull from 0 loads a space's whole log into memory and answers it as one JSON body, with no paging. Both run under the single store mutex, so one large sync stalls every other request while it runs. This takes authentication, and it's fine at two users.
- **What unauthenticated requests cost, besides #1 and #3:**
  - a JWT-shaped bearer costs one signature check;
  - an opaque bearer costs one indexed lookup under the store mutex;
  - `/api/health` costs a `SELECT 1` under the store mutex;
  - unknown-`kid` JWTs trigger at most one JWKS fetch per 30 s cooldown.
- **Logs:** the server writes no access log with client addresses. Caddy's is the only record.

## Deployment checks for M5 (not findings)

- **Port 8080:** don't publish it on the host. Reach the server only through Caddy on the tailnet. #1 and #3 assume that only tailnet peers can reach it.
- **Caddy:** until #1, #3 and #4 are fixed, set `timeouts { read_header read_body idle }` and a `request_body { max_size }` for `/api/mcp` and `/api/v1/*`. `/api/v1/sync` needs 16 MiB.
- **Authentik, email binding:** check the `email` scope mapping on the instance. Authentik's default "OpenID 'email'" mapping has historically returned `email_verified: True` for every user. If it still does, the imported-account binding (M1 #7's fix) trusts any address an `iwilldo-users` member sets on their own profile. Either stop users from changing their email, use a mapping that reports real verification, or have both users sign in once right after `import-wbd`. I could not check this here: live systems are off limits.
- **Authentik, usernames:** users must not be able to change their own username. Invites bind by `preferred_username`.
- **Offboarding:** agent tokens are independent of the IdP account. Removing someone from `iwilldo-users` stops their sign-ins within the access-token lifetime (5 min), but not their agents. Revoke those with `iwilldo-server agent revoke`; there is no "disable user" command.
- **Dependency advisories:** nothing runs `cargo-deny` or `cargo-audit` (T1 has no advisory check). Add one from the flake. I didn't run one: the flake has no such tool, and the rules forbid global installs.
- **Compose:** when `deploy/` lands, review it. It should use a read-only root, which works (see the image check below), `cap_drop: [ALL]`, `no-new-privileges` and a 0700 data directory (#6).
- **Import report:** roles-1 makes the fork's viewers, editors and admins members with write access. The import report counts them; check it before the migration.

## Checked and found sound

- **JWT verification** (`auth.rs`), covered by `tests/auth.rs`, 15 of 15 green on this commit:
  - algorithms: only RS256/384/512 and ES256/384, and each must match the JWK (`kty`, `alg`, curve). So there is no `none` and no HMAC confusion;
  - keys: a `kid` lookup; a token without a `kid` is accepted only when exactly one key fits;
  - claims: `iss` must match exactly; `aud` must contain an accepted client; `azp` must be an accepted client, and `scope` must be present, so ID tokens are refused; `exp`, `iss`, `aud` and `sub` are required, `sub` must be non-empty, and `nbf` is checked; the leeway is 60 s.
- **JWKS:** refetches are single-flight, with a 30 s cooldown and a 1 h TTL, and a 10 s HTTP timeout. Cached keys keep working through an IdP outage, and the answer is 503 only when no key applies. Discovery reads the issuer's own `jwks_uri`.
- **Agent tokens:**
  - minting: 32 bytes of OS randomness, base64url, with the `iwd_` prefix;
  - storage: only the SHA-256 (`CHECK (length(hash) = 32)`). The lookup is by hash, so it leaks no timing about the secret;
  - revocation: it deletes the hashes, and the lookup also requires `revoked = 0`;
  - import: only the fork's agent tokens (uuidv4) are imported, not its plain user tokens (`migrate/src/import.rs:603–634`);
  - telling them apart: JWTs and agent tokens are distinguished by their dot count.
- **The Accept matrix:**
  - user tokens only, through `UserCaller` or the events handler: sync, events, me, profile, space create/rename/delete, invites, members, agents. An agent can't mint agents;
  - user or agent tokens: `/api/mcp` and the five REST routes;
  - no token: `/api/health`.
- **Authorization:**
  - management API: `require_member` or `require_owner` on every space route. Agent revocation is limited to the caller's own agents;
  - sync: `forbidden` per space;
  - events: membership is checked per hint;
  - MCP and REST: everything goes through `read_space`/`write_space` (`require_member`), and every id, anchor and section is resolved inside the one space.
- **Cross-space probe:** scratch test `foreign_ids_never_cross_spaces`. Bob used Alice's task, section, project and space ids through 8 MCP calls (`get_items`, `get_project`, `search`, `move_tasks` with a foreign section, then a foreign anchor, `update_tasks`, `delete_tasks`) and 5 REST calls. He got only "not found", "Space not found", the anchor error or 403. No title leaked, and Alice's task was unchanged.
- **No existence oracle:** unknown and foreign spaces answer alike (403 on the management API and REST, "Space not found" on MCP, `forbidden` on sync).
- **Membership:**
  - a removed member (`active = 0`) neither reads nor hears;
  - a re-invite restores them as a member, never as the owner, and the owner can't be removed;
  - profiles and agent names in responses are limited to co-members (former members of shared spaces included, by design).
- **Input:**
  - a 16 MiB body limit on every route, MCP included (413);
  - serde_json's recursion limit (128) on every JSON parse, so depth can't overflow the stack. The tree walks and MCP's element count are iterative (M1 #4 is fixed);
  - MCP batches of at most 100, and at most 10,000 elements per tool call;
  - REST params, body and query are validated by the zod port; path ids are parsed as UUIDs;
  - names are bounded at 1 KiB and usernames at 150 bytes, and colours are checked;
  - all SQL is parameterised (`format!` only splices constant column lists).
- **MCP JSON-RPC:**
  - messages are classified strictly; notifications and responses get 202, and unknown methods −32601;
  - batches over 100 get 400, and a repeated id is answered once;
  - ids are echoed as serialised JSON, and the protocol-version header is reflected only JSON-escaped.
- **Transport:** there is no HTTP/2 (`h2` isn't in `Cargo.lock`), so the rapid-reset class doesn't apply. There are no cookies, so CSRF doesn't apply, and no CORS headers.
- **Logs and secrets:**
  - tokens are never logged; auth failures log only the error kind;
  - `tracing-subscriber` 0.3.24 escapes control characters, and values are `Debug`-quoted;
  - a new agent token appears once: on stdout for `agent create`, or in the `POST /api/v1/agents` response. Only the agent's id is logged;
  - SQLite errors answer "storage error", with the detail only in the log.
- **The image** (`nix build .#server-image`, inspected):
  - user `1000:1000`; the entrypoint is the binary;
  - the closure is the server, glibc, libgcc, libidn2 and libunistring. There is no shell or coreutils: the only file in `/bin` is `/bin/iwilldo-server`;
  - the healthcheck is the binary's own `healthcheck`, in exec form, and probes loopback for `0.0.0.0`.
- **Read-only root:** checked with `bubblewrap`, running the image's own binary (`/nix/store/j4cb…-iwilldo-server-0.1.0`) as uid 1000. The root held only `/nix` (read-only) and `/data` (read-write); everything else, `/tmp` included, was read-only. The healthcheck, space creation, sync with the inbox, agent minting and MCP `list_projects` all worked. Nothing was written outside `/data`, and the log had no warnings. `temp_store = MEMORY` means no temp files.
- **dev-oidc:**
  - it is a dev-dependency only, and absent from the image;
  - it reproduces Authentik's access and ID token difference (`azp`, `scope`), so the ID-token tests mean something;
  - `server-dev` binds loopback.
- **Binding imported users:** by a verified email only (M1 #7's fix). An unverified match is 403, but see the Authentik check above.

## Reproducing

- **Where they ran:** a detached worktree of `main` (`2259e19`) in this session's scratchpad, `…/scratchpad/sec`. The tests are not committed, because they assert today's behaviour; each fix should invert its test into a regression test.
- **The files:**
  - `crates/server/tests/security_scratch.rs`: 13 tests, every finding plus the cross-space probe and the control. All 13 pass on `2259e19`.
  - `…/scratchpad/rofs.sh`: the read-only-root check (bubblewrap, loopback dev-oidc).
- **The commands:**
  - `nix develop -c cargo test -p iwilldo-server --test security_scratch -- --test-threads=1 --nocapture`. Use one thread, because the RSS measurements need it; #3's two tests take about 40 s each.
  - `bash rofs.sh`, after `cargo build -p iwilldo-dev-oidc --bin dev-oidc` and `nix build .#iwilldo-server`.
