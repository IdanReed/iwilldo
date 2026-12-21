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

- `spaces/01a29710-82b1-7b64-96e7-e7f98568fee5/`: Home

## Import report

Imported at 2026-12-22 09:00 UTC (time zone UTC, stamp node 0069646f2d776264).

### Imported

- 4 users (0 with an OIDC subject), 1 spaces, 4 memberships
- 3 agents (1 revoked) with 2 token hashes
- 4 folders, 6 projects, 8 sections, 10 templates
- 14 tasks: 2 done, 3 in the trash, 10 scheduled, 4 stashed, 4 recurring instances
- 8 checklist items (3 of trashed tasks)
- 448 registers in all

| Space | Members | Projects | Sections | Tasks | Trashed | Templates | Registers |
|---|---|---|---|---|---|---|---|
| Home (`01a29710-82b1-7b64-96e7-e7f98568fee5`) | 4 | 6 | 8 | 14 | 3 | 10 | 448 |

### Archived (legacy archive)

- 3 notes (1 trashed), 2 comments
- 0 attachments (0 bytes, 0 index rows)
- 0 mindmaps with 0 nodes
- 9 rows of times and durations

### Converted

- roles: admin → member × 1
- roles: editor → member × 1
- roles: viewer → member × 1
- rule of template "Vitamins" (`01a29710-84cd-7dfa-bd01-7e6f1f9d086e`): `FREQ=DAILY;INTERVAL=1;BYHOUR=9;BYMINUTE=30` → `FREQ=DAILY;INTERVAL=1` (time of day (BYHOUR/BYMINUTE/BYSECOND) dropped)
- rule of template "Hydrate" (`01a29710-84d0-7ca2-a1c2-5f158ac9d7d0`): `FREQ=HOURLY;INTERVAL=2` → `FREQ=DAILY;INTERVAL=1` (sub-daily rule (times are cut): every day instead)
- rule of template "Freeform" (`01a29710-84d2-7569-85d1-f095bc38c9bd`): `INTERVAL=3` → `FREQ=DAILY;INTERVAL=1` (sub-daily rule (times are cut): every day instead)
- trashed task "Try trail shoes" (`01a29710-842a-70cd-a5f0-54b15266bb91`): section `01a29710-8429-7a02-903c-4af4f6808d36` is gone, put into the inbox
- trashed task "Return old pair" (`01a29710-842e-7ed4-8a6c-a8f99d3ec76a`): section `01a29710-8429-7a02-903c-4af4f6808d36` is gone, put into the inbox

### Skipped

- deleted space "(name not kept)" (`01a29710-8371-7cf3-891e-01daa5da2a79`): 1 tasks, 0 in the trash
- 1 plain API token(s) of owner@example.test (only agent tokens carry over)
- 1 plain API token(s) of partner@example.test (only agent tokens carry over)
- 1 plain API token(s) of helper@example.test (only agent tokens carry over)
- 1 plain API token(s) of guest@example.test (only agent tokens carry over)
- pending invite of pending@example.test as editor to space `01a29710-82b1-7b64-96e7-e7f98568fee5` (invite again by username)
- trash row of "Meditate" (`569cfb18-c424-5360-8eb1-18c11bc12254`): the task is live again, so the live one is imported
- 1 built-in background photo links
- dropped: agent_profiles (agents come from the main database) × 1
- dropped: derived indexes and counts (recomputed) × 74
- dropped: member_profiles (names and colours come from the accounts, profile-1) × 4
- dropped: rows with Yjs documents (titleDoc/contentDoc; their Markdown text is kept) × 2
- dropped: storage migration markers × 9
- dropped: sync logs and state (IWillDo syncs its own) × 254
- dropped: users.password (IWillDo has no passwords) × 4

### Warnings

None.
