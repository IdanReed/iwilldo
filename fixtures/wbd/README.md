# fixtures/wbd: storage written by the old Ido server itself

Each directory is one **synthetic** session against the pinned fork image
(`ghcr.io/idanreed/ido:0.17.0-3@sha256:cb547657…`, the fork's `251ba447`),
recorded by `tools/old-ido` (PLAN.md §3 and §6; `docs/spikes/s4-old-ido.md`).
Nothing here comes from the live Ido: every user, token and task was made up
by the cast (`tools/old-ido/cast.json`) and the op script, inside a throwaway
local container. The SQLite files hold synthetic password hashes and bearer
tokens that only ever worked against that container.

## Layout of a case

| Path | What |
|---|---|
| `db/*.sqlite` | The fork's databases after the script, copied with SQLite's backup API while the server was stopped: `main-main.sqlite`, one `user-<userId>.sqlite` per user, one `space-<spaceId>.sqlite` per space. No WAL, 1 KiB pages, vacuumed. |
| `attachments/<spaceId>/<attachmentId>` | Attachment bytes (the fork's `WBD_STORAGE_PATH/attachments`). |
| `dump.json` | The cast's ids, emails and names (no secrets), and every table's row count per file. |
| `mcp.json` | The transcript: each step's request, raw response and normalised response, plus `today` and the captured ids (`vars`). |
| `tools-list.json` | The fork's MCP `initialize` result and `tools/list` (19 tools): the contract M2 B3 matches. |
| `import/` | The importer's goldens: `import.json` (the normalised `ImportData`) and `archive/` (the legacy archive). `docs/migration.md` §6. |

The directory mirrors the fork's storage directory, so it is what
`iwilldo-server import-wbd` reads (`db/` plus `attachments/`).

## Cases

- **`m0-first`**: `tools/old-ido/scripts/m0-first.json`. Four users (owner,
  editor, admin, viewer) and a pending invite in one space, a second space
  owned by the editor, a retired agent; every kept MCP tool family, the REST
  subset `ido-api` uses, recurring templates (REST), and the cut features the
  importer archives (notes, comments, a mindmap, an attachment, times,
  durations). 64 steps: 42 MCP, 21 REST, 1 restart; 6 expected errors.
- **`m1-nesting`**: `tools/old-ido/scripts/m1-nesting.json`. A seven-level
  tree (folders in folders, a project in a project, a folder in a project), a
  template-only project, templates of every frequency (an `RRULE:` prefix,
  `BYDAY` + `UNTIL`, `BYMONTHDAY` + `COUNT`, yearly, a `BYHOUR` time part, an
  hourly and a FREQ-less sub-daily rule) with checklists, times and
  durations; done, trashed and note-converted instances (the fork regenerates
  the last two on restart: one id is both live and in the trash); trashed
  tasks with their day, stash and checklist; a deleted project's trashed
  tasks (their section is gone); a REST-deleted project; a lifted folder;
  live and trashed notes with comments; and a deleted space (`Studio`).
  58 steps: 31 MCP, 26 REST, 1 restart; 1 expected error.
- **`m1-shared`**: `tools/old-ido/scripts/m1-shared.json`. The shared space
  worked on by four members and their agents: an extra live agent each for
  the owner and the admin, a revoked one for the editor (plus the cast's),
  plain API tokens, a pending and a revoked invite, a member (the viewer) who
  left while assigned a task, ownership of `Studio` transferred from its
  creator and the space renamed, profile changes, project default assignees,
  every assignee state, tasks made by members directly (REST) and through
  agents (MCP), comments with replies and edits on tasks, a template, a note
  and a mindmap topic, attachments on every kind of parent (a cover, a
  Markdown `wbd-attachment:` reference, a file linked twice, an unlinked
  file), a mindmap with task, note, nested and floating topics, times,
  durations and a public link. 67 steps: 19 MCP, 32 REST, 16 tRPC.

## Who reads them

- `crates/migrate` tests (T1): the HyperDB reader decodes every row, and the
  kept entities match what the script did.
- `old-ido-contract` (T1): each transcript still parses and normalises.
- `nix run .#wbd-diff` (T4): the fork, run again, must answer the script
  exactly like `mcp.json` after normalisation, and its fresh dump must decode.
- `crates/migrate` importer tests (T1): the goldens in each case's `import/`,
  and what each case must import to (`tests/import_cases.rs`).
- M2 B3: the T4 runner's first case.

## Regenerating

Needs Docker on the host (the image is public on GHCR and pulled by digest).

```sh
nix run .#wbd-fixtures -- m1-nesting               # one case, or none for all
# or by hand:
nix run .#old-ido -- fixture tools/old-ido/scripts/m0-first.json fixtures/wbd/m0-first
nix run .#wbd-inspect -- fixtures/wbd/m0-first     # reader check
UPDATE_GOLDENS=1 cargo nextest run -p iwilldo-migrate   # in `nix develop`; review the diff
```

`fixture` starts a fresh container, provisions the cast, runs the script,
dumps, and removes the container. All ids, timestamps and the recording date
change on every run; the normalised transcript does not (`old-ido compare`
of two runs reports every step identical), and the reader and importer tests
look entities up by the names in `dump.json` and their titles, so they pass
unchanged. The importer goldens (`import/`) change with every run and are
rewritten with `UPDATE_GOLDENS=1`. Change the tests only when the script
changes what the data holds.
