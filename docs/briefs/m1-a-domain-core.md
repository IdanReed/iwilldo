# M1 · A-domain-core: SpaceData, operations, drop rules, queries

Read `docs/briefs/README.md` first. Then PLAN.md §3, §5; `docs/adr/0002-domain-sync-contract.md` (the contract); `docs/deviations.md`; and the fork survey: `docs/fork/data-model.md`, `ordering-and-moves.md`, `assignees-and-members.md`, `trash-search-undo.md` (§1 trash, §3 undo for context). The survey cites the fork (`~/local/projects/Ido` @ `251ba447`, read-only) by `path:line`; read the fork's code and tests wherever the survey is not enough.

## Goal

Implement the bodies of the contract in `crates/domain` for: `SpaceData::apply`/`value` (`space.rs`), every operation in `ops.rs`, the drop rules in `drop.rs`, and the queries in `query.rs` (except `upcoming`, which delegates to the recurrence track). Port the fork's tests for these behaviours. The core (M2), the server's MCP/REST (M2) and the importer all build on this, so behaviour must match the fork except where `docs/deviations.md` says otherwise.

A parallel track, **A-domain-rec**, owns `recurrence.rs`, `search.rs`, `capture.rs` and `crates/domain/Cargo.toml`'s dependencies. Until it merges, those functions are `todo!()`: don't call them from your tests (a plan/agenda test with templates waits for the merge; say so in your report).

## You own

- `crates/domain/src/space.rs`, `ops.rs`, `drop.rs`, `query.rs`, `order_key.rs`, and any new private modules you add (e.g. `src/ops/…`, `src/tree.rs`).
- `crates/domain/tests/` files **not** prefixed `recurrence_`, `search_` or `capture_`.
- The `docs/test-port.md` rows whose fork tests you port (set status `ported`, fill "Ported to"), and rows you decide not to port (status `skip` with the reason). Only rows in your area.

Read-only: `ids.rs`, `date.rs`, `model.rs`, `fields.rs`, `error.rs`, `lib.rs` (public contract types: request changes in your report; you may add new public helper functions in your own files), everything outside `crates/domain`.

## Requirements

- **`SpaceData::apply`** exactly as its doc says (materialisation rule, defaults = the fork's new-row values, tombstones final, kind conflicts ignored). Property tests: applying the same writes in one batch or one by one gives the same state; applying a write twice is idempotent.
- **Operations** per their docs and the survey: positions via `order_key::plan_move` over the destination list as displayed; one write per move unless keys tie or are exhausted; the default-assignee stamp on every path that gives a task a day while it has none; errors with the fork's messages (`docs/fork/mcp.md` and `rest.md` list them) and the right `ErrorKind`; batch operations all or nothing.
- **Order keys** (`order_key.rs`): accept the fork's keys (`a0`, `a0Xk9`, keys ending in `0`) as stored values and as bounds, as the module doc says; property tests that keys stay strictly between their bounds and that `plan_move` puts the item at the requested index.
- **Drop rules**: `can_drop` reproduces the fork's acceptance matrix (port `dropRules.test.ts` in full, including the revalidation tests) and `drop` reproduces `appHandleDrop`/`appHandleDropMany` (§5.3–5.4 of `ordering-and-moves.md`), with selection order kept.
- **Queries** per their docs: list orders (§3 of `ordering-and-moves.md`), the tree with repair on read (port `projectTree.test.ts`), overdue, Today, plan days, the agenda (≤ 62 days), trash list, checklist order.
- **Ported fork tests** (PLAN §5 "fork tests to port first"): ordering, drop rules, entry merge (adapted to registers; deviation `order-2`), assignees, trash, selection/bulk actions, project tree, projects/sections/stash/overdue. A ported test that has to change (registers instead of rows, a deviation) cites the deviation id in a comment; propose any new deviation in your report.
- Invariant property tests: a task has at most one day; trash keeps day/stash/checklist for restore; restore with a deleted section lands in the inbox; deleting a project never loses a task (they're all in the trash); the tree is always acyclic after repair.

## Verify

- T0: `cargo nextest run -p iwilldo-domain`, clippy `-D warnings`, fmt.
- T1: `nix flake check -L` green on your branch rebased on `main`.

## Done when

- No `todo!()` left in your files; T1 green with pass counts; `docs/test-port.md` rows in your area are `ported` or `skip` with reasons, and your report gives the totals (ported / skipped / adapted).
