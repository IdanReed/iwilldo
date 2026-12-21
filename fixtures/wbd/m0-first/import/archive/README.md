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

- `spaces/01a29493-93fc-7965-a5f5-751fb7a03022/`: Home
- `spaces/01a29493-94ce-733a-b3bd-a07a395e7e47/`: Studio

## Import report

Imported at 2026-12-21 09:00 UTC (time zone UTC, stamp node 0069646f2d776264).

### Imported

- 4 users (0 with an OIDC subject), 2 spaces, 5 memberships
- 3 agents (1 revoked) with 2 token hashes
- 1 folders, 6 projects, 9 sections, 3 templates
- 17 tasks: 2 done, 2 in the trash, 12 scheduled, 2 stashed, 2 recurring instances
- 6 checklist items (0 of trashed tasks)
- 396 registers in all

| Space | Members | Projects | Sections | Tasks | Trashed | Templates | Registers |
|---|---|---|---|---|---|---|---|
| Home (`01a29493-93fc-7965-a5f5-751fb7a03022`) | 4 | 4 | 7 | 16 | 2 | 3 | 355 |
| Studio (`01a29493-94ce-733a-b3bd-a07a395e7e47`) | 1 | 2 | 2 | 1 | 0 | 0 | 41 |

### Archived (legacy archive)

- 1 notes (0 trashed), 3 comments
- 1 attachments (28 bytes, 1 index rows)
- 1 mindmaps with 2 nodes
- 3 rows of times and durations

### Converted

- roles: admin → member × 1
- roles: editor → member × 1
- roles: viewer → member × 1
- trashed task "Post job ad" (`01a29493-95cb-7dff-8c5c-527b173a3dec`): section `01a29493-9574-7c84-a920-0766ee2490bd` is gone, put into the inbox

### Skipped

- 1 plain API token(s) of owner@example.test (only agent tokens carry over)
- 1 plain API token(s) of partner@example.test (only agent tokens carry over)
- 1 plain API token(s) of helper@example.test (only agent tokens carry over)
- 1 plain API token(s) of guest@example.test (only agent tokens carry over)
- pending invite of pending@example.test as editor to space `01a29493-93fc-7965-a5f5-751fb7a03022` (invite again by username)
- 2 built-in background photo links
- dropped: agent_profiles (agents come from the main database) × 3
- dropped: derived indexes and counts (recomputed) × 86
- dropped: member_profiles (names and colours come from the accounts, profile-1) × 5
- dropped: rows with Yjs documents (titleDoc/contentDoc; their Markdown text is kept) × 4
- dropped: storage migration markers × 18
- dropped: sync logs and state (IWillDo syncs its own) × 228
- dropped: users.password (IWillDo has no passwords) × 4

### Warnings

None.
