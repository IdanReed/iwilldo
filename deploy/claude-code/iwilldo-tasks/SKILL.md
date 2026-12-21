---
name: iwilldo-tasks
description: Add, schedule, reschedule, stash, complete, move or reorder tasks in IWillDo — idan's self-hosted weekly planner, the rewrite of Ido — through its `iwilldo` MCP server. Use when asked to put something on the todo list, planner, IWillDo, Ido or Idun, plan a day or week, push a task to another day, or move tasks between projects and sections.
---

# Tasks in IWillDo

The `iwilldo` MCP server (tools `mcp__iwilldo__*`; load them with ToolSearch
when they are deferred) is the way in, exact positions included.
`iwilldo-api` (REST) is only a fallback for reading a list's order as JSON.

## The model

- A **space** holds projects (nested in folders); a **project** holds ordered
  **sections**; a section holds **tasks** and recurring **templates**. One
  project is the **Inbox**; a task created without `sectionId` lands there.
- A task has at most one **date** (`YYYY-MM-DD`, its day's list) and may also
  sit in the **stash** (the focus list), independent of its date.
- There are **no times of day and no durations**: a task is planned for a
  day, never a time. `time` and `durationMinutes` are accepted and ignored,
  so never promise a time.
- `nature`: `red` must do, `green` nice to do.
- `assignee`: a space member's email; `null` means anyone.

## Request → call

| Request | Call |
|---|---|
| add X | `create_tasks [{title}]` → Inbox |
| add X to a project | `list_projects` → section ID → `create_tasks` with `sectionId` |
| add X on Friday | `create_tasks` with `date` |
| add X to my focus list | `create_tasks` with `stash: true` |
| move X to another project or section | `move_tasks {id, sectionId}` (lands at the end of the section) |
| put X first, last, before or after Y in a section | `move_tasks {id, sectionId, placement}` |
| push X to tomorrow, reschedule | `schedule_tasks {id, date}` |
| put X first, last, before or after Y on a day | `schedule_tasks {id, date, placement}` |
| unschedule X | `schedule_tasks {id, date: null}` |
| stash / unstash X | `schedule_tasks {id, stash: true\|false}` |
| X is done, rename, set nature, assign | `update_tasks` |
| what's on this week | `get_agenda` (≤ 62 days, plus overdue and stash) |

## Steps

1. **Resolve dates yourself** from today's date: dates are idan's local
   dates, weeks start on Monday, "next week" is the Monday after this one.
2. **Find IDs, never guess them.** `list_projects` once per session for
   project and section IDs; `search` (word-prefix match over titles and
   descriptions) or `get_agenda` for existing tasks. Several plausible
   matches → ask which one.
3. **One call per request.** Write tools take arrays (≤ 100) and are all or
   nothing: put every change of the request into a single call.
4. **Report** from the lines the tool returns: title · date · project /
   section.
5. A result reading "The change is saved, but reading it back failed" means
   the write landed — **never repeat it**.

## Exact positions: `placement`

`placement` is `{"kind":"first"}`, `{"kind":"last"}`, or
`{"kind":"before"|"after","anchorId":"<sibling task ID>"}`.

- **In a section** (`move_tasks`): among the section's todo tasks and
  templates; the anchor is one of them. Without `placement` the task goes to
  the end.
- **On a day** (`schedule_tasks`): needs a `date` string; the anchor is a
  task of that day. Without `placement` a new date appends, and the same
  date keeps the task where it is.
- **Within the task's own day, use an anchor.** `first`/`last` on the day a
  task is already on leave it where it is; `before`/`after` a neighbour
  moves it.
- An anchor outside the destination list fails the whole call ("Placement
  anchor must be an entity in the destination collection").

```text
move_tasks     {"moves":   [{"id": "<taskId>", "sectionId": "<sectionId>", "placement": {"kind": "first"}}]}
schedule_tasks {"changes": [{"id": "<taskId>", "date": "2026-12-22", "placement": {"kind": "after", "anchorId": "<taskId>"}}]}
```

The order comes back in `get_project` (a section) and `get_agenda` (a day).
As JSON, through REST: `iwilldo-api METHOD PATH [JSON]`, PATH under
`/api/v1`, a literal `{space}` becomes the account's only space:

```bash
iwilldo-api GET '/spaces/{space}/daily-lists/2026-12-22/items'
iwilldo-api GET '/spaces/{space}/sections/<sectionId>/items'
```

## Rules

- **Completed tasks can't be moved** (either API refuses) **or stashed**.
  Moving one means reopening it first (`update_tasks` `state: todo`) — only
  if asked. A done task can still be scheduled.
- **Scheduling doesn't unstash**: scheduling a stashed task for a day keeps
  it in the stash unless the same change passes `stash: false`.
- **Deleting is on request only.** `delete_tasks` moves to the trash (30
  days, restorable in the app).
- There are **no notes and no comments** in IWillDo; Ido's are in the legacy
  archive, not in any tool.
- With several spaces, a tool error lists them — pass `spaceId`.

## When the tools are missing

- `claude mcp list` shows `iwilldo` failing: run `iwilldo-mcp-headers`. It
  must print `{"Authorization":"Bearer …"}` (it reads
  `/run/secrets/iwilldo/mcp-token`); the workspace must be trusted, or
  Claude Code skips the helper; the server answers only on the tailnet
  (`curl https://iwilldo.svc.idanreed.com/api/health` → `{"ok":true}`).
- 401 "A valid bearer token is required": the token was revoked or never
  minted in IWillDo. Mint one in any IWillDo app under Settings → Agent
  tokens (shown once), or on the server with `iwilldo-server agent create`,
  and put it in sops as `iwilldo/mcp-token`.
- `iwilldo` not registered at all: the one-time `claude mcp add-json`
  command is in `nixos-de/modules/home/iwilldo.nix`.
