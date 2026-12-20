# M0 · S4: the old-Ido harness and the HyperDB reader

Read `docs/briefs/README.md` first. Then PLAN.md §3 ("Migration from the live Ido"), §4 (MCP contract, REST subset), §6 (T4), §9 M0 (S4).

## Goal

Run the **pinned fork image** locally under Docker from a nix app, provision a user and an agent token headlessly, drive it with a scripted MCP session, dump its SQLite files, open them with a Rust HyperDB reader, and commit the first synthetic `fixtures/wbd/` set. This is the base of T4 (`wbd-diff`, M2 B3) and of the importer goldens (M1 A-migrate).

The image: `ghcr.io/idanreed/ido:0.17.0-3@sha256:cb547657f5759c6f52d34353251f58dfd99f650737bb00e2c8200d0f4ad032ac` (the fork's `ido-v0.17.0-3` tag, which points at `251ba447`; public on GHCR). Always pin by digest.

## You own

- `nix/wbd.nix`
- `tools/old-ido/` (scripts, op scripts, docker/compose bits)
- `crates/migrate/` (`iwilldo-migrate`; at M0 only the HyperDB **reader** and its tests; the mapping to IWillDo entities is M1)
- `fixtures/wbd/`
- `docs/spikes/s4-old-ido.md` (your spike report)

## Build

1. **Run the fork.** Read the fork's `Dockerfile`, `apps/api` (startup, env vars, auth, where it writes SQLite) to learn how to start it with a temp data directory on a free local port, with no Turso/S3/Redis/telemetry/captcha/email. `nix run .#old-ido -- up|down|status` (Docker from the host; the nix app provides the CLI tools it needs). Never point anything at the live `ido.svc.idanreed.com`.
2. **Provision headlessly.** Create a user and an agent token for the MCP endpoint without a browser: through the fork's own API (password sign-up/sign-in, then the agent-token endpoint), or by seeding its SQLite before start if that's the only way. Whatever you do must be reproducible from the nix app, and documented. Configure the fork so OIDC isn't needed (it supports password accounts; IWillDo cuts them, the harness may use them).
3. **Scripted MCP session.** `nix run .#old-ido -- mcp <script>` sends a JSON list of MCP tool calls (Streamable HTTP at `/api/mcp`, `Authorization: Bearer <agent token>`) and writes the normalised responses. A first script exercises every kept tool family (list_projects, create_project, create_folder, create_tasks with nature/assignee/checklist where supported, schedule_tasks, move_tasks, update_tasks, search, get_agenda, get_items, delete_tasks, and template/recurrence creation if MCP can do it, otherwise through the REST/tRPC API). Capture the fork's `tools/list` output too (it's the contract M2 B3 must match).
4. **Dump.** `nix run .#old-ido -- dump <dir>` copies the data directory's SQLite files (`main-main.sqlite`, `user-*.sqlite`, `space-*.sqlite`, …) consistently (stop the container, or use SQLite's backup API).
5. **HyperDB reader** (`crates/migrate`): opens a dump directory, lists the files and tables, and decodes each row's `data` JSON into typed Rust structs for the kept entities (spaces, members/profiles, projects, folders, sections, tasks, checklists, templates, daily-list entries, stash entries, agents/tokens) and raw JSON for the rest (notes, comments, attachments, mindmaps). Tests run against `fixtures/wbd/`.
6. **Fixtures.** `fixtures/wbd/<case>/`: the dumped SQLite files of a synthetic session (only data your script created; never live data), plus the MCP transcript (`mcp.json`) and the `tools/list` output. Keep them small (prune WAL, `VACUUM`). Write `fixtures/wbd/README.md` saying how to regenerate them.
7. **`nix/wbd.nix`**: the `old-ido` app; a `verify.t4` stub step that brings the fork up, runs the first script, and tears down (M2 B3 builds the real `wbd-diff` on it).

## Verify

- T1 `nix flake check -L` (the reader's tests on `fixtures/wbd/` run in it, with no Docker).
- `nix run .#old-ido -- up && nix run .#old-ido -- mcp tools/old-ido/scripts/<first>.json && nix run .#old-ido -- dump <tmp> && nix run .#old-ido -- down` green, and `nix run .#wbd-diff` runs your t4 stub green.

## Done when

- Both of the above are green on your branch rebased on `main`, with counts (tools listed, calls made, rows read per table).
- `docs/spikes/s4-old-ido.md` documents: how the fork is started and provisioned, its env vars, where data lives, the HyperDB file and table layout you found (every table, with example `data` JSON per kept entity), the MCP transport details (headers, session handling, JSON vs SSE responses), and anything surprising.
