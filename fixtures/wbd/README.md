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

The directory mirrors the fork's storage directory, so it is what
`iwilldo-server import-wbd` reads (`db/` plus `attachments/`).

## Cases

- **`m0-first`**: `tools/old-ido/scripts/m0-first.json`. Four users (owner,
  editor, admin, viewer) and a pending invite in one space, a second space
  owned by the editor, a retired agent; every kept MCP tool family, the REST
  subset `ido-api` uses, recurring templates (REST), and the cut features the
  importer archives (notes, comments, a mindmap, an attachment, times,
  durations). 64 steps: 42 MCP, 21 REST, 1 restart; 6 expected errors.

## Who reads them

- `crates/migrate` tests (T1): the HyperDB reader decodes every row, and the
  kept entities match what the script did.
- `old-ido-contract` (T1): each transcript still parses and normalises.
- `nix run .#wbd-diff` (T4): the fork, run again, must answer the script
  exactly like `mcp.json` after normalisation, and its fresh dump must decode.
- M1 A-migrate: importer goldens. M2 B3: the T4 runner's first case.

## Regenerating

Needs Docker on the host (the image is public on GHCR and pulled by digest).

```sh
nix run .#old-ido -- fixture tools/old-ido/scripts/m0-first.json fixtures/wbd/m0-first
nix run .#wbd-inspect -- fixtures/wbd/m0-first     # reader check
cargo nextest run -p iwilldo-migrate                # in `nix develop`
```

`fixture` starts a fresh container, provisions the cast, runs the script,
dumps, and removes the container. All ids, timestamps and the recording date
change on every run; the normalised transcript does not (`old-ido compare`
of two runs reports every step identical), and the reader tests look entities
up by the names in `dump.json`, so they pass unchanged. Change the tests only
when the script changes what the data holds.
