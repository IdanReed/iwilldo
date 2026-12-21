# M2 · B3: MCP, the REST subset, and T4 (`wbd-diff`)

Read `docs/briefs/README.md` first. Then PLAN.md §4 (MCP contract, REST subset, Claude Code), §6 (T4); ADR 0003 §Server; `docs/fork/mcp.md` (every tool verbatim) and `docs/fork/rest.md`; `docs/deviations.md`; `crates/server/src/lib.rs` (the seam B2 implements in parallel); `docs/spikes/s4-old-ido.md` and `tools/old-ido/` (the old-Ido harness).

## Goal

`/api/mcp` and the REST subset on our server, answering like the fork for the kept features, and the T4 runner that proves it: the same random op scripts against the pinned fork image and our server, normalised outputs diffed, failures minimised into `fixtures/wbd-diff/` and replayed in T1.

## You own

- `crates/server/src/mcp/**`, `crates/server/src/rest/**` (built only on the seam: `authenticate(.., Accept::UserOrAgent)`, `spaces_of`, `read_space`, `write_space`, `now`).
- `crates/wbd-diff/` (the runner: op-script generator with a seed, executor for both servers, normaliser, differ, minimiser), `fixtures/wbd-diff/`, the T1 replay test (our server alone, in process).
- `nix/wbd.nix` additions (the `wbd-diff` T4 step replacing S4's stub; keep `old-ido`), `tools/old-ido/` changes you need.
- `docs/mcp.md` (IWillDo's MCP contract: the 16 tools, deltas from the fork, the outline grammar) and `docs/rest.md`.

## Requirements

- **MCP**: rmcp `=3.16.0` in stateless Streamable HTTP with JSON responses if it can match the fork's wire behaviour (S4: `Accept` header rules, 202 for notifications, batches, `isError` results, `annotations`, `execution.taskSupport`); otherwise a hand-rolled JSON-RPC handler (PLAN §1 fallback; record the choice in `docs/mcp.md` and ADR 0001's rmcp row via your report). The 16 tools with the fork's names, descriptions (minus cut features), schemas, validation errors and text outlines; `schedule_tasks`/`move_tasks` gain `placement`; `time`/`durationMinutes` accepted and ignored; `serverInfo` `iwilldo`; ≤ 100 entries all or nothing; the agenda ≤ 62 days; outputs never list notes. Every write goes through `write_space` (domain operations), every read through `read_space`.
- **REST**: the subset's paths, bodies, statuses and error JSON exactly as `docs/fork/rest.md` (with deviation fixes such as the post-write assignee).
- **T4**: `nix run .#wbd-diff -- --cases N [--seed S]` brings both servers up (the fork via the S4 harness; ours from the workspace build, with dev-oidc or an agent token), runs N generated scripts covering every kept tool and REST route (including errors and limits), normalises what legitimately differs (ids, order-token values → order, timestamps, serverInfo, the deviations' MCP-visible effects, generation timing), and fails on any other diff, writing a minimised case to `fixtures/wbd-diff/<n>.json`. The migration round trip (the fork's dump → `import-wbd` → our MCP outputs equal the fork's) joins T4 when A-migrate and B2's CLI land; stub it clearly until then.
- Port the fork's MCP and REST tests marked for `server` in `docs/test-port.md` (status `ported`, "Ported to").

## Verify

T0; T1 `nix flake check -L` (the replay test runs there, no Docker); T4 `nix run .#wbd-diff -- --cases 2000` green (report seed and counts) once B2 has merged — until then run it against your branch merged with B2's latest, and say so.

## Done when

No `todo!()` in your files; T1 green; T4 2000 cases with 0 diffs (PLAN §9 M2 gate) or each remaining diff listed with its cause.
