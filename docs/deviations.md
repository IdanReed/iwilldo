# Deviations from the fork

Every intentional divergence from the behaviour of the Ido fork (`IdanReed/Ido` @ `251ba447`) for a kept feature (PLAN.md §5), with the reason. Cut features (PLAN.md §0) are not listed here. Ported fork tests change only with an entry here.

| Id | Area | Fork behaviour | IWillDo behaviour | Reason |
|---|---|---|---|---|
| plan-1 | Descriptions | Yjs rich text; concurrent edits merge | Markdown plain text, one LWW register: the later edit wins | PLAN.md §1 "Rich text" (accepted trade-off, two users) |
| plan-2 | Times | A daily entry can carry a time and a duration | A task is planned for a day only; times and durations are dropped (archived as CSV at import) | PLAN.md §0 "Cut" |
| order-1 | Section order | Equal order keys sort tasks before templates (then by id) | `(key, id)` across tasks and templates | Simpler, deterministic; ties only arise from concurrent offline edits |
| order-2 | Concurrent schedules | Two daily entries for one task: the later-*created* entry wins (`entryMerge`) | One `day` register per task: the later *write* wins | PLAN §3 composite registers; no entry ids |
| move-1 | Move dialog, one task | `moveTaskToProject` keeps the task's old order key in the new section | Appends to the project's first section, like the multi-select move and MCP | The fork's single-task path looks like a bug (R0 open question) |
| del-1 | Deleting projects and sections | Web/REST hard-delete contents; only MCP trashes tasks and refuses projects with templates | Every surface: tasks go to the trash; a project or section holding templates is refused; the inbox and its section can't be deleted | PLAN §5 ("a project holding templates can't be deleted") on every surface; nothing is lost without the trash |
| rec-1 | Deleted recurring instances | Trashing today's instance can regenerate it (same id) on the next run | Generation skips any id the space knows, live, trashed or tombstoned | Fork bug (R0 `recurrence.md` §8.4) |
| rec-2 | Generated values | Instance order keys jittered, checklist copies get random ids (doubled checklists after concurrent generation) | Every generated value is a pure function of template + date (deterministic keys and checklist ids) and is stamped `Hlc::generated(date)`, older than any edit | PLAN §3: replicas generating the same instance write identical values, and a real edit always wins |
| rec-3 | RRULE `UNTIL` | Local midnight serialised in UTC, compared with UTC-midnight occurrences (time-zone dependent) | `UNTIL` is an inclusive local date | Deterministic across zones |
| rec-4 | Sub-daily rules | HOURLY/MINUTELY accepted (REST, dev UI) | Rejected; the importer converts them to `FREQ=DAILY;INTERVAL=1` and lists them in the import report | Times are cut (PLAN §0) |
| roles-1 | Roles | owner/admin/editor/viewer; admins manage members | owner/member; only the owner manages members | PLAN §3 |
| profile-1 | Member profiles | Every MCP call rewrites the caller's profile to `{name: email local part, no colour}` | Profiles come from the user account (name, colour); MCP never resets them | Fork side effect (S4, R0) |
| keys-1 | Default keymap | (see `docs/fork/ui-commands.md`) | The fork's keys where PLAN §5 differs (e.g. convert to template `Shift-T`); PLAN's extra keys kept (Plan⇄Today toggle, previous/next week, roll overdue) | Muscle memory (PLAN §5), plus the new features |
| sync-1 | Sync protocol | tRPC/WebSocket v4 sessions, per-client cursors, no server or dataset identity | PLAN §3: `POST /api/v1/sync` with per-space cursors, a server id, a dataset id, SSE hints | PLAN §1 |
| undo-1 | Undo | Title and description edits are not undoable (`undoIgnore`; the rich-text editor has its own history) | Every edit, text included, is one undo step | Text is edited as a whole field and submitted, so undoing it is the expected behaviour |
| order-3 | New order keys | Section moves are bounded by todo items only | New keys are placed relative to every row of the destination list (done and trashed included) | Same order on screen; avoids ties when a done task is reopened |
| sched-1 | Scheduling to the current day | REST `placement: last` on the task's current day moves it to the end | `First`/`Last` on the current day leave it in place (MCP's behaviour); an anchor still moves it | One rule for every surface |
| del-1b | Inbox sections | Only the deterministic inbox section is protected (REST) | Every section of the inbox project can't be moved or deleted | The inbox is one list |
| trash-1 | Purge | Purging a task that isn't trashed is a silent no-op | `Conflict` | Surfaces a caller bug instead of hiding it |
