# Ido legacy archive

What IWillDo doesn't keep from Ido (PLAN.md §0 "Cut"), written once when the data was imported. Ido's own databases stay the authoritative copy; this is the readable one.

| Path | Holds |
|---|---|
| `report.json` | The import report (also below). |
| `spaces/<space>/notes/<project>.md` | Each project's notes by section, trashed notes included (`_unfiled.md`: notes whose project is gone). |
| `spaces/<space>/comments/<item>.md` | The comments on each task, template, note or mindmap topic, with replies. |
| `spaces/<space>/attachments/index.csv` | Every file of the space and each place it was used (item, cover, background, a Markdown `wbd-attachment:` reference, or none). Texts kept in IWillDo still say `wbd-attachment:<id>`; look the id up here. |
| `spaces/<space>/attachments/files/<id>/<name>` | The files themselves. |
| `spaces/<space>/mindmaps/<mindmap>.opml` | Each mindmap as an OPML outline (task and note nodes carry their ids). |
| `spaces/<space>/times.csv` | The times of day and durations IWillDo drops, per task and template. |
| `truncated/<space>/<id>.<field>.md` | Full texts of fields cut to fit IWillDo's limits. |

Spaces:

- `spaces/01a29710-a39d-768f-bbf2-f32efbef16e9/`: Home
- `spaces/01a29710-a451-7b2a-8b11-cc3c7e41e073/`: Shared studio

## Import report

Imported at 2026-12-22 09:00 UTC (time zone UTC, stamp node 0069646f2d776264).

### Imported

- 4 users (0 with an OIDC subject), 2 spaces, 5 memberships
- 6 agents (2 revoked) with 4 token hashes
- 0 folders, 6 projects, 9 sections, 1 templates
- 14 tasks: 1 done, 0 in the trash, 14 scheduled, 1 stashed, 1 recurring instances
- 4 checklist items (0 of trashed tasks)
- 319 registers in all

| Space | Members | Projects | Sections | Tasks | Trashed | Templates | Registers |
|---|---|---|---|---|---|---|---|
| Home (`01a29710-a39d-768f-bbf2-f32efbef16e9`) | 3 | 4 | 7 | 12 | 0 | 1 | 265 |
| Shared studio (`01a29710-a451-7b2a-8b11-cc3c7e41e073`) | 2 | 2 | 2 | 2 | 0 | 0 | 54 |

### Archived (legacy archive)

- 1 notes (0 trashed), 5 comments
- 6 attachments (321 bytes, 10 index rows)
- 1 mindmaps with 7 nodes
- 6 rows of times and durations

### Converted

- roles: admin → member × 2
- roles: editor → member × 1

### Skipped

- 2 plain API token(s) of owner@example.test (only agent tokens carry over)
- 1 plain API token(s) of partner@example.test (only agent tokens carry over)
- 2 plain API token(s) of helper@example.test (only agent tokens carry over)
- 1 plain API token(s) of guest@example.test (only agent tokens carry over)
- pending invite of pending@example.test as editor to space `01a29710-a39d-768f-bbf2-f32efbef16e9` (invite again by username)
- pending invite of later@example.test as viewer to space `01a29710-a39d-768f-bbf2-f32efbef16e9` (invite again by username)
- 2 built-in background photo links
- dropped: agent_profiles (agents come from the main database) × 4
- dropped: derived indexes and counts (recomputed) × 102
- dropped: member_profiles (names and colours come from the accounts, profile-1) × 6
- dropped: rows with Yjs documents (titleDoc/contentDoc; their Markdown text is kept) × 7
- dropped: storage migration markers × 18
- dropped: sync logs and state (IWillDo syncs its own) × 234
- dropped: users.password (IWillDo has no passwords) × 4
- 1 rows of `main.space_public_links`

### Warnings

None.
