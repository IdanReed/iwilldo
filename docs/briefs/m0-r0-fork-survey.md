# M0 · R0: fork behaviour survey (read-only research)

Read `docs/briefs/README.md` first. Then PLAN.md §0, §3, §4, §5 (all of it: what's kept and cut, and the fork behaviour to keep exactly).

## Goal

The orchestrator writes the M1 contract (domain types, registers, `Change`, store signatures) and the M2 contracts (Crux events and view models, MCP and REST wire types) from your survey. Produce a precise, source-referenced description of how the fork (`~/local/projects/Ido` @ `251ba447`, read-only) behaves for every **kept** feature, and an inventory of its tests. Precision beats prose: quote types, field names, constants, error strings and algorithms, with `path:line` references.

You write documentation only; no code.

## You own

- `docs/fork/` (new)
- `docs/test-port.md` (fill in the inventory table; keep its header)

## Produce

1. `docs/fork/data-model.md`: every HyperDB table/slice the kept features use (spaces, members and roles, member profiles, agents and agent tokens, folders, projects incl. inbox and default assignee, sections, tasks, checklist items, task templates, daily lists and their entries, stash, trash), with every field, its type, defaults, and invariants. How IDs are made (uuid versions, deterministic ids: inbox project/section, recurring instances). Which database file each lives in (`main-main`, `user-*`, `space-*`). Note fields that exist only for cut features (times, durations, notes, comments, attachments, mindmaps, backgrounds), so the importer can archive them.
2. `docs/fork/ordering-and-moves.md`: order tokens (the fractional-index scheme, alphabet, tie-breaking), how done tasks sort (`done_at`/toggle time), every move: reorder in a section, move to another section/project, schedule to a day (daily list entries), unschedule, stash/unstash, roll overdue to today; **the drop rules** (what dropping a task on a project, section, day, stash, or another task means; what's rejected); "a task has at most one day", "the stash is independent of the day; scheduling never unstashes"; multi-select bulk moves; copy/cut/paste.
3. `docs/fork/recurrence.md`: templates (fields, RRULE format and library, start date), the 2-week generation window, when and where generation runs, instance ids and how generated values are stamped, edits to a template vs an instance, converting task ⇄ template, deleting a template, "a project holding templates can't be deleted".
4. `docs/fork/assignees-and-members.md`: unset vs `null` ("Anyone") vs user; the project default assignee applied the first time a task is scheduled; Yours/All filtering; member names/colours; roles (owner/admin/editor/viewer) and what each may do.
5. `docs/fork/trash-search-undo.md`: trash (`trashed_at`, 30-day purge, restore, what trashing a project/folder does), search (the tokenizer, prefix matching, what's indexed, ranking, limits), undo/redo (what's undoable, granularity, history limits).
6. `docs/fork/sync.md`: the fork's sync protocol (per-field LWW, HLCs, change log, cursors, spaces), as a reference for IWillDo's (PLAN §3 differs; note the differences).
7. `docs/fork/mcp.md`: the MCP server: transport (stateless Streamable HTTP, JSON responses, headers, auth), the server `instructions` text, and **every tool**: name, description text verbatim, input JSON schema verbatim, output format (the text outline: exact line formats, ordering, how IDs appear, empty states), validation rules and error messages, limits (≤100 entries, all-or-nothing, agenda ≤62 days). Mark what changes for IWillDo (the 3 comment tools and `time`/`durationMinutes` go, notes leave the outputs, `schedule_tasks`/`move_tasks` gain `placement`).
8. `docs/fork/rest.md`: the REST subset `ido-api` uses (PLAN §4): each path's method, request body, response body, status codes, errors, auth; plus `GET /api/health`.
9. `docs/fork/ui-commands.md`: the fork's keyboard shortcut set and command list (focus, moves, nature, schedule, stash, convert to template, zen, etc.), with what each does, as the base of the TUI/GUI default keymap.
10. `docs/test-port.md`: one row per test (`describe`/`it` level) in `apps/slices` and `apps/api` (and any other app that tests kept behaviour): file, test name, the feature, and a proposed status: **port** (kept feature; say which IWillDo crate: `domain`, `sync`, `server`, `core`), or **skip** with the reason (cut feature, web-only UI, Yjs, etc.). PLAN §5 lists the families to port first.

## Done when

- The ten documents exist and are committed (commit each one as you finish it).
- Every claim has a `path:line` reference into the fork.
- Your report lists open questions where the fork's behaviour is ambiguous or inconsistent, and anything in PLAN.md that contradicts what you found.

Verify: `nix flake check -L` still green after rebasing (you touch docs only, so it's a formality).
