# Fork: assignees, members, profiles and roles

Paths are relative to `~/local/projects/Ido` @ `251ba447`.

Kept in IWillDo (PLAN §0 "assignees with project default assignees and the Yours/All view, member names and colours", §3, §4, §5). **[cut]** marks what PLAN §0 drops: the read-only viewer role (every member can edit), public guest links, email invites and password accounts.

## 1. Assignee: three states

Fields (`apps/slices/src/space/tables.ts`):

```ts
// tasks (:43-45)
// The member expected to do it. Absent: never set, so the project's default
// owner applies when it is first scheduled. null: explicitly anyone.
assignee: v.optional(v.union(v.string(), v.null())),
// task_templates (:92-93)
// Copied to each generated task (see the task's field).
assignee: v.optional(v.union(v.string(), v.null())),
// projects (:142-144)
// The member its tasks are assigned to when first scheduled; null or absent
// for a shared project.
defaultAssignee: v.optional(v.union(v.string(), v.null())),
```

| Value | Meaning | Ref |
|---|---|---|
| absent (`undefined`) | never set; the project's `defaultAssignee` fills it the first time the task gets a DailyEntry (§2) | `tables.ts:43-45`; `docs/sharing.md:109-112` |
| `null` | an explicit "Anyone"; the default never overwrites it | same; proposal `docs/proposals/2026-12-19-feat-task-assignees.md:26-29` |
| `"<userId>"` | the member (main-DB user id) expected to do it | |

"Absent means never set, and `null` means a member chose "Anyone"; the two differ only in that the project's `defaultAssignee` fills an absent one when `createDailyEntry` first schedules the task." (`docs/sharing.md:109-112`). Notes have no assignee (proposal :34-35).

For a project, `null` and absent both mean "Shared (anyone)": the stamp checks truthiness (`if (project?.defaultAssignee)`, `dailyEntries.ts:522`). The web picker labels it `"Shared (anyone)"` (`apps/web/src/components/ProjectView/ProjectAppearance.tsx:28-41`, help text "Unassigned tasks go to the owner when they're first scheduled.").

**No UI path returns a task to "absent"**: the web picker writes `event.target.value || null` (`apps/web/src/components/Assignee/AssigneeSelect.tsx:32`), bulk assign writes `null` (§4), MCP `null` = anyone, REST `null` = anyone.

Wire representations:
- REST collapses the two empty states: `assignee: task.assignee ?? null` (`apps/api/src/services/tasks.ts:159`), templates likewise (`services/items.ts:71`), projects `defaultAssignee: defaultAssignee ?? null` (`services/projects.ts:155`). Schema text: `"The space member (user ID) expected to do it, or null when anyone can"` (`apps/api/src/http/schemas.ts:107-112`); project: `"The member a task with no assignee gets when it is first scheduled, or null for a shared project"` (:127-129).
- MCP task lines add `for you` (assignee = caller), `for <email>` (from `member_profiles`), or `for another member` (unknown id), only when the assignee is truthy (`apps/api/src/mcp/views.ts:381-388`).

## 2. The project default assignee ("project owner")

The only stamping code (`apps/slices/src/space/dailyEntries.ts:509-526`):

```ts
// A task first scheduled with no assignee gets its project's default owner.
// The value comes from the project row, never the current user, so devices
// generating the same recurring task stamp the same member.
function* assignProjectDefaultOwner(taskId: string) {
  const task = yield* taskById({ id: taskId });
  if (!task || task.assignee !== undefined) return;
  const [section] = yield* selectFrom(projectSectionsTable, "byId")
    .where((q) => q.eq("id", task.projectSectionId)).limit(1);
  if (!section) return;
  const [project] = yield* selectFrom(projectsTable, "byId")
    .where((q) => q.eq("id", section.projectId)).limit(1);
  if (project?.defaultAssignee)
    yield* upsertRows(tasksTable, [{ ...task, assignee: project.defaultAssignee }]);
}
```

It is called from exactly one place, `createDailyEntry` (:528-552, line 550), i.e. whenever a task without a DailyEntry gets one. The project is the task's **current** section's project at that moment.

Entry points that reach `createDailyEntry` (so the stamp applies):

| Entry point | Path | Ref |
|---|---|---|
| Schedule to a date (web date picker, `t`/keyboard schedule, REST `POST …/tasks/{id}/schedule`, MCP `create_tasks` with `date`, MCP `schedule_tasks`) | `scheduleTask` → `addToDailyList` → `upsertDailyEntry` → `createDailyEntry` when the task has no entry | `dailyEntries.ts:743-760`, `:690-741`, `:580-605`; `apps/api/src/services/scheduling.ts:72`; `apps/api/src/mcp/bulk.ts:173`, `:270` |
| Bulk schedule of a selection | `scheduleListItems` → `scheduleTask` | `apps/slices/src/space/selection.ts:206-216` |
| Drag/drop onto a day list or onto a day entry (from a project, the stash, another day) | `dailyListHandleDrop` → `addToDailyList`; `dailyEntryHandleDrop` → `upsertDailyEntry` | `apps/slices/src/space/dailyLists.ts:372-414`; `dailyEntries.ts:464-481` |
| New task created in a day column | `createTaskInList` → `addToDailyList` | `dailyLists.ts:343-369` |
| New task next to a scheduled task (`o`/`O` in a day) | `createDailyEntrySibling` → `createDailyEntry` | `dailyEntries.ts:607-640` |
| Recurring generation | `createEntryInDailyList` → `createDailyEntry` (after the generated task got the template's assignee, so only an absent template assignee falls through to the project) | `dailyEntries.ts:663-688`; `taskTemplates.ts:116`, `:790-794` |

Not stamped:
- **Moving an already-scheduled task to another day**: `upsertDailyEntry` takes the `updateDailyEntry` branch (`dailyEntries.ts:589-601`). Neither does changing the project's owner later (test below).
- **Stashing** (stash entries never call it).
- **Trash restore**: re-inserts the snapshot's DailyEntry directly (`trash.ts:100`).
- **Receiving a synced entry**: the stamp is in the action, not a hook; the device that created the entry stamped it.
- Moving a scheduled task to another project.

Test `apps/slices/src/space/assignees.test.ts:134-158`: in project `owned` (`defaultAssignee: "bob"`), scheduling gives unset → `"bob"`, `null` stays `null`, `"ada"` stays `"ada"`; in project `shared` (no default) unset stays `undefined`; after changing the default to `"ada"`, rescheduling the first task keeps `"bob"`. Test `:160-195`: generated tasks get the template's assignee (`"ada"`), or else the project's owner (`"bob"`).

The proposal states the rule: "The default is stamped in `createDailyEntry`, the one place a task first gets a day. Moving it to another day, or changing the project's owner, leaves assigned tasks alone." (`docs/proposals/2026-12-19-feat-task-assignees.md:30-33`).

Writing `defaultAssignee`: web project settings (`ProjectAppearance.tsx:25-44`, shown when the space has >1 member profile or a default is set), REST `PATCH /spaces/:spaceId/projects/:projectId` body `defaultAssignee: z.string().min(1).nullable().optional()` (`schemas.ts:113`, `:195`; not accepted on create, `:173`), **not settable through MCP** (no `defaultAssignee` in `apps/api/src/mcp`).

## 3. Validation of assignee values

| Surface | Rule | Ref |
|---|---|---|
| Slices (all actions) | none: any string or `null` | `docs/sharing.md:114-116` "Nothing checks that the id is still a member" |
| Web pickers | options = `member_profiles` rows (`memberName(member)` + `" (you)"`), plus `"Former member"` for an id with no profile row | `AssigneeSelect.tsx:23-48` |
| REST | `AssigneeInputSchema = z.string().min(1).nullable().optional()`: any non-empty string, no membership check | `schemas.ts:113`; tasks `:698`, templates `:465`, projects `:195` |
| MCP `update_tasks` | `assignee: z.email().nullable().optional()`; the email is matched case-insensitively against `member_profiles.email`, else the whole batch fails with `` `no member has email ${assignee}` `` | `apps/api/src/mcp/server.ts:288`, `:300`; `apps/api/src/mcp/bulk.ts:204-218` |

MCP tool description, verbatim: `"Change up to 100 tasks in one call: title, description, done/todo, nature, duration, assignee (a space member's email). null clears a field; a null assignee means anyone."` (`server.ts:287-288`). MCP `create_tasks` has no assignee parameter; MCP shows and matches **emails**, never display names.

Members who leave: "An assignee who leaves the space keeps their chip from the remaining profile row and can be cleared like any other." (proposal :45-46); `member_profiles` rows are never deleted (`docs/sharing.md:144-147`), so MCP still accepts a former member's email.

Who may assign: viewers can't (pickers follow `canEdit`; proposal :47-48; `apps/web/src/components/ItemDetails/shared.tsx:352-365`).

## 4. Setting assignees

- Task/template details: `AssigneeDetailRow` with `noneLabel="Anyone"`, hidden in a one-member space unless the item already has an assignee (`apps/web/src/components/ItemDetails/shared.tsx:343-373`).
- Multi-select bulk: `setListItemsAssignee({ listItems, assignee: string | null })` sets every selected task **and template** (notes and entries are resolved to their items; notes ignored) (`apps/slices/src/space/selection.ts:160-182`; web `apps/web/src/components/Selection/useSelectionActions.ts:243-249`; test `assignees.test.ts:214-230`: assign then clear to `null`).
- Conversions keep the assignee both ways (`taskTemplates.ts:644`, `tasks.ts:541-543`; test `assignees.test.ts:197-212`). Copies keep it (`selection.ts:260-300` spreads the original). Backups round-trip it (test `:232-271`).

## 5. "Yours / All"

Web only, a **per-device, per-space** preference, not synced (`apps/web/src/components/Assignee/assignees.ts:36-54`, zustand `persist` under localStorage key `"assignee-view"`, state `yours: Record<spaceId, boolean>`, default `false` = All).

```ts
// "Yours" hides only tasks assigned to someone else; unassigned ones stay.
export const assignedToOther = (assignee: string | null | undefined) =>
  Boolean(assignee) && assignee !== authUtils.getUserId();          // :32-34
// Only a space with other members has anything to narrow.
export function useYoursOnly() {
  const shared = useSpaceMembers().length > 1;
  const yours = useAssigneeView((state) => state.yours[spaceId] ?? false);
  return shared && yours;                                            // :56-62
}
```

So **"Yours" shows: assignee = me, absent, or `null`**; it hides only a truthy assignee that isn't me. "Shared" means more than one `member_profiles` row (which includes former members, §6).

Where it applies:

| View | Effect | Ref |
|---|---|---|
| Timeline / plan day columns (`DaysBoard`) | hides others' todo and done tasks, and projected template occurrences whose `template.assignee` is someone else; emptiness and the hidden-day default still count them | `apps/web/src/components/DaysBoard/DaysBoard.tsx:198-214`; toggle in `NavPanel.tsx:130` |
| Calendar | skips others' tasks and template occurrences | `apps/web/src/components/Calendar/useCalendarEvents.ts:48-77`; toggle `CalendarPage.tsx:301` |
| Mindmap **[cut]** | dims instead of hiding | `MindmapNodeCard.tsx:141` |
| Project views, the stash, search, sidebar counts, day counts, the minimap, keyboard reordering | **not filtered** | `docs/sharing.md:123-125`; proposal :21-22 ("filtering project views" out of scope); no use in `components/Stash` |
| MCP / REST | no filter | |

## 6. Member names and colours (`member_profiles`)

Space table, server-owned, synced, preloaded (`tables.ts:620-637`):

```ts
// The email, name and color of each user who has synced or used the API in
// the space, so clients can name creators and assignees offline. The server
// writes a row from its account table; members never write it.
export const memberProfileType = "memberProfile";
export const memberProfilesTable = defineTable("member_profiles", {
  type: v.literal(memberProfileType),
  id: v.string(),          // The user's ID.
  email: v.string(),
  // Absent on rows written before names; clients fall back to the email.
  name: v.optional(v.string()),
  // A projectColors key; absent for none.
  color: v.optional(v.string()),
}).index("byIds", ["id"]);
registerSpaceSyncableTable(memberProfilesTable, memberProfileType, { serverOwned: true });
```

- Name: `memberName(p) = p.name ?? defaultMemberName(p.email)`, `defaultMemberName = (email) => email.split("@")[0] || email` (`apps/slices/src/space/memberProfiles.ts:12-17`).
- Colour: a `projectColors` key, `["red","orange","yellow","green","teal","blue","purple","pink"]` (`tables.ts:173-182`). Chips render only preset keys (`isProjectColorPreset`), as `projectColorHex[color]` text on a `${hex}2e` background; without a colour, a neutral chip (`apps/web/src/components/Assignee/assignees.ts:24-30`, `AssigneeChip.tsx`). Unknown id → name `"unknown"`.
- Source: the main DB `users` row: `displayName?: string`, `color?: string` ("The name and projectColors key other space members see on assigned tasks; absent until set, when the name is the email's local part.", `apps/api/src/slices/tables.ts:13-16`). Set by tRPC `updateProfile` with input `{ name: z.string().trim().min(1).max(32), color: z.enum(projectColors).nullable() }` (`apps/api/src/appRouter.ts:152-159`); `null` removes the colour (`apps/api/src/services/profile.ts:19-40`). OIDC sign-in does not set a name.
- Writers (`recordMemberProfileIfChanged`, which writes only when email/name/color changed, `apps/api/src/sharing/memberProfiles.ts:14-38`; `recordMemberProfile`, `memberProfiles.ts:38-65`):
  - opening a sync session (`apps/api/src/sync/routes.ts:92-93`, `:183-186` "Once per session: keeps the member's email current for other members");
  - every v1 request into a space (`apps/api/src/http/v1.ts:97`);
  - every MCP call (`apps/api/src/mcp/space.ts:76`);
  - `updateProfile`, into every live space of the user at once (`services/profile.ts:59-84`).
- Rows are never deleted, so removed members still name their tasks (`docs/sharing.md:144-147`).
- **Fork bug**: the MCP route builds the caller as `{ id: user.id, email: user.email }` (`apps/api/src/mcp/routes.ts:70-71`), dropping `name`/`color` that `authenticateBearerToken` provides (`services/authentication.ts:61-67`). So an MCP call rewrites the profile with the default name and no colour, and the user's next sync session or REST call restores it.

`agent_profiles` (`tables.ts:639-654`): `{ type: "agentProfile", id: agentId, userId, name }`, server-owned, written on each MCP call (`mcp/space.ts:28-45`), used to name `createdByAgent`. Agents are not members: "an agent acts with its user's role" (`docs/sharing.md:137-139`).

## 7. Creators

- `createdBy?: string` (accountable user) and `createdByAgent?: string` (the agent that wrote it) on tasks, templates, notes, projects, sections, checklist items, mindmaps, mindmap nodes, attachments (`tables.ts`; `docs/sync.md:27-30`). Folders have none (`tables.ts:159-166`).
- Set from the `currentUser` trait when a row is created: `createdByField()` → `{ createdBy: userId, createdByAgent? }`, `{}` without a trait ("Absent in demo mode, migrations, and server-side merges") (`apps/slices/src/traits/currentUser.ts:25-45`). The server adds the trait per request (`services/databaseAccess.ts:113`; MCP `currentUserTrait(caller.user.id, caller.agent.id)`, `mcp/space.ts:87`).
- Replacements keep the creator (`keepCreatedBy`: conversions, generated tasks); copies take the copier (`withoutCreator`, "A copy belongs to whoever makes it", `currentUser.ts:47-61`; `selection.ts:281-300`).
- The server does not verify `createdBy` ("members of a space are trusted collaborators", `docs/sharing.md:133-135`).
- **Backfill** (`apps/slices/src/space/creatorBackfill.ts`): once per space, on the server when it first opens the space DB (`apps/api/src/db/db.ts:394-399`), every row of those tables without `createdBy` gets the registered owner's id, in batches of 500, recorded as space migration `"creator-backfill-v1"`. Clients don't backfill (`docs/sharing.md:149-154`).
- MCP output names creators other than the caller: `by <email>` / `by another member`, and `via <agent name>` / `via an AI assistant` for agents other than the caller (`mcp/views.ts:260-274`).

## 8. Membership and roles

### 8.1 Where it lives

| Fact | Table | Ref |
|---|---|---|
| Membership + role (authority) | main DB `space_members { id: "${spaceId}:${userId}", spaceId, userId, role, createdAt: number }`, indexes `bySpaceId [spaceId, createdAt]`, `byUserId` | `apps/api/src/sharing/tables.ts:3-22`; `sharing/actions.ts:45` |
| Roles | `"owner" \| "admin" \| "editor" \| "viewer"`; `InviteRole = Exclude<SpaceRole, "owner">` | `sharing/tables.ts:3-10` |
| Registration / owner of record | main DB `dbs { id, type: "user"\|"space", userId, deletedAt?: number }` ("Set when a space is deleted; the row stays so no one can register it again") | `apps/api/src/slices/tables.ts:47-54` |
| Member's list of spaces | user DB `spaces { id, type: "space", name, role?, createdAt: string, updatedAt: string }`; role absent = `"owner"` (pre-sharing) | `apps/slices/src/user/tables.ts:3-24` (`spaceRoleOf`, :27-28) |
| Invites | main DB `space_invites` (§8.4) | `sharing/tables.ts:24-44` |
| Public links **[cut]** | main DB `space_public_links` | `sharing/tables.ts:46-56` |

`getSpaceRole(spaceId, userId)` (`apps/api/src/services/databaseAccess.ts:32-75`) is the single check: a `space_members` row wins; else a `dbs` row with `deletedAt` → `ResourceNotFoundError("Space")`, owned by someone else → `DatabaseAccessDeniedError` (`"Access denied to space"`); else a space in the caller's own list (created offline) is registered and the caller becomes `owner` (`resolveSpaceRole`, `sharing/actions.ts:178-210`). The client reads `role` only to adapt the UI (`docs/sharing.md:15-19`).

Predicates (`apps/slices/src/user/tables.ts:29-31`):

```ts
export const canWrite = (role: SpaceRole) => role !== "viewer";
export const canManage = (role: SpaceRole) => role === "owner" || role === "admin";
```

### 8.2 What each role may do

| Action | owner | admin | editor | viewer | Ref / error |
|---|---|---|---|---|---|
| Read the space (sync download, MCP reads, REST GET) | ✓ | ✓ | ✓ | ✓ | |
| Write content (sync upload, REST non-GET, MCP write tools) | ✓ | ✓ | ✓ | ✗ | `SpaceReadOnlyError`: message `"You have view-only access to this space"`, code `SPACE_READ_ONLY` (`databaseAccess.ts:22-30`) |
| Assign tasks, set project owner | ✓ | ✓ | ✓ | ✗ (UI disabled) | proposal :47-48 |
| List members | ✓ | ✓ | ✓ | ✓ | invites and the public link only for managers (`sharing/service.ts:105-142`) |
| Invite, revoke invites | ✓ | ✓ | ✗ | ✗ | `requireManager` → `SharingForbiddenError` default `"You can't manage members of this space"` (`sharing/actions.ts:31-36`, `:212-216`, `:248`, `:285`) |
| Change a member's role (to admin/editor/viewer) | ✓ | ✓ | ✗ | ✗ | target owner → `"The owner's role can't be changed"`; target not a member → `BadRequestError("This person is not a member")` (`actions.ts:218-222`, `:367-383`) |
| Remove a member | ✓ (not self) | ✓ (not the owner) | ✗ | ✗ | owner target → `"The owner can't leave; transfer ownership or delete the space"` (`actions.ts:403-430`) |
| Leave | ✗ (must transfer or delete) | ✓ | ✓ | ✓ | same function with actor = self (`actions.ts:403-412`) |
| Rename the space | ✓ | ✓ | ✗ | ✗ | `"Only owners and admins can rename a space"` (`sharing/service.ts:355-379`) |
| Transfer ownership | ✓ | ✗ | ✗ | ✗ | `"Only the owner can transfer ownership"`; old owner becomes `admin`, `dbs.userId` moves (`actions.ts:385-401`; `service.ts:343-351`) |
| Delete the space | ✓ | ✗ | ✗ | ✗ | `"Only the owner can delete a space"` (`service.ts:416-436`) |
| Public link on/off **[cut]** | ✓ | ✓ | ✗ | ✗ | `actions.ts:150-176` |

Admins can therefore change or remove other admins (only the owner is protected). Test: `apps/api/src/sharing/sharing.test.ts:294-333` ("only owners and admins manage members, and nobody demotes the owner"; editor invite → `SharingForbiddenError`; inviting an existing member → `"already a member"`).

Delete vs leave (`service.ts:438-460`): the caller sends the action it confirmed; `action !== (owner ? "delete" : "leave")` → `SharingForbiddenError("Your role in this space changed. Reload and try again.")`. REST `DELETE /spaces/:spaceId?action=delete|leave` (default delete; description: "The owner deletes the space for every member; anyone else leaves it with `action=leave`. A mismatched `action` fails with 403, so a role change can't turn a leave into a delete.", `apps/api/src/http/v1/spaces.ts:147-196`). Deleting sets `dbs.deletedAt`, deletes members, invites, public link, calendar sources, and removes the space from every member's list (`actions.ts:432-453`; `service.ts:416-436`). Removing a member deletes their `space_members` row and their list row; data already on their devices stays (`docs/sharing.md:69-73`).

### 8.3 How viewers are kept from writing **[cut in IWillDo]**

- Sync: a session with uploads from a viewer → 403 `{ error, code: "SPACE_READ_ONLY" }`; empty uploads still download (`apps/api/src/sync/routes.ts:68`, `:144-148`; `docs/sharing.md:34-35`).
- REST: a `preValidation` hook refuses every non-GET/HEAD request under `/spaces/:spaceId` (except `/spaces/:spaceId` itself, whose handlers check their own role rules) before validation → 403 `{ code: "FORBIDDEN", message }` (`apps/api/src/http/v1.ts:76-99`; `http/errors.ts:20-36`). Other access failures: 403 `"You do not have access to this space"`.
- MCP: `openSpace(caller, spaceId, write)` throws `SpaceReadOnlyError` for write tools (`apps/api/src/mcp/space.ts:47-73`).
- Client: `installReadOnlyGuard` aborts any transaction writing a synced table without the `skip-sync` trait (`ReadOnlySpaceError`, same message) and skips inbox creation and upkeep (recurring generation, trash purge); on-demand rows such as empty day lists are written with `skip-sync` (`apps/web/src/store/spaceAccess.ts:13-82`; `docs/sharing.md:37-47`). A space not yet in the local list opens view-only (`spaceAccess.ts:24-28`).
- tRPC sharing errors map to `FORBIDDEN` / `NOT_FOUND` / `CONFLICT` / `BAD_REQUEST` (`apps/api/src/sharing/router.ts:40-56`).

### 8.4 Invites

Main DB `space_invites` (`sharing/tables.ts:24-44`): `{ id: uuidv7, spaceId, email (normalized), role: "admin"|"editor"|"viewer", tokenHash, token?, invitedBy, createdAt, expiresAt, acceptedBy? }`, indexes `byTokenHash` (uniqhash), `bySpaceEmail`, `byEmail`.

- Create (manager only): token `randomBytes(32).toString("base64url")`, `tokenHash = sha256(token)` hex (`apps/api/src/email/actions.ts:36-37`), `expiresAt = now + INVITE_TTL_MS` with `INVITE_TTL_MS = 7 * 24 * 3_600_000` (`actions.ts:29`). One live invite per address: re-inviting deletes the previous one (`actions.ts:253-261`). Inviting a current member → `ConflictError("This person is already a member")` (:250-251). The link is emailed when email is configured; the token is kept so managers can copy the link (`service.ts:181-219`; `docs/sharing.md:55-62`).
- Accept (`actions.ts:295-344`; `service.ts:287-319`): by link token (opening the link proves the address; no verified email needed) or by invite id from the in-app list (verified email required when the server sends email). Errors: `InviteNotFoundError` `"This invite is invalid or has expired"` (expired, unknown, claimed by another user, or claimed earlier by a since-removed member); wrong account → `SharingForbiddenError(`This invite was sent to ${invite.email}. Sign in with that address to join.`)`. Joining sets `acceptedBy`, inserts the member with the invite's role (an existing member keeps their role), writes the space into the joiner's list (name copied from the owner's list, fallback `"Shared space"`, `service.ts:55-77`), then deletes the invite (`consumeInvite`).
- Decline (invitee) and revoke (manager) delete the row (`actions.ts:281-293`, `:354-365`).

## Differences from PLAN.md

1. **Roles.** PLAN §3 keeps `owner` and `member` ("both can edit, only the owner manages members and deletes the space"). The fork has four roles; **admins** also invite, change roles, remove members and rename the space; editors and viewers cannot. PLAN §3's migration maps admin/editor/viewer → `member`, so former admins lose member management and renaming; former viewers gain write access. Renaming the space isn't assigned to a role in PLAN: in the fork only owner/admin may rename.
2. **Invites.** PLAN §4: the owner adds a member by Authentik username and a pending invite binds at that user's first sign-in. The fork invites by **email** with a 7-day single-use link token (or an in-app list for verified addresses). The importer should not carry pending invites over (they are token-based and expire in 7 days); this is a new flow, not a port.
3. **MemberProfile fields.** PLAN §3 lists `user id, name, colour`. The fork also stores **`email`**, and MCP needs it: task lines print `for <email>` / `by <email>`, and `update_tasks.assignee` is an email (§3, §1). Keep `email` in IWillDo's MemberProfile (Authentik `email`) for MCP parity, or T4 will diff.
4. **Default name.** Fork: `name ?? email local part`. PLAN §4 creates users from `sub`, `preferred_username`, `email`; using `preferred_username` as the default name would diverge from the fork for users without a display name (deviation entry if chosen).
5. **"Yours/All" scope.** PLAN §5 lists Yours/All in every shell but not which views. In the fork it filters only the plan/timeline day columns and the calendar (projected occurrences included); project views, the stash and counts are unfiltered (§5). The core's source views should follow that unless a deviation says otherwise.
6. **Assignee validation.** PLAN doesn't say; the fork validates only on MCP (email → member profile, former members included) and in the web picker. REST accepts any string. IWillDo's domain should decide (and T4 will exercise MCP's `no member has email …`).
7. **Absent vs `null` over REST**: REST reports both as `null` (§1), so the REST subset cannot round-trip "unset"; PLAN's `assignee (unset/anyone/user)` matches the slices, not REST.

## Open questions

1. **MCP resets member profiles** (§6 fork bug): each MCP call writes the default name and no colour; the next sync restores them. T4's `for <email>` lines are unaffected, but a T4 diff of `member_profiles` or chip colours would see the flip-flop. Fix in IWillDo (deviation) or ignore.
2. **Admin semantics after migration**: should IWillDo's `member` be allowed to rename the space (fork: admin yes, editor no)? PLAN leaves rename unassigned.
3. **Assignee of removed members**: the fork keeps the id and the chip; MCP still accepts the former member's email. IWillDo needs the profile row to outlive membership to do the same.
4. **Former members count as "shared"**: the Yours toggle and the assignee row appear whenever >1 profile row exists, including members who left. Keep (parity) or count current members only?
5. **Default stamp on sync merge**: two devices scheduling the same unset task concurrently both stamp the same `defaultAssignee` (read from the project row), but if the project's owner changed on one device in between they can stamp different members; LWW decides. Fine for IWillDo's composite registers, but the stamp must stay inside the same write as the `day` register.
6. Pre-sharing spaces (a `dbs` row but no `space_members` row) become owner-registered on first access (§8.1); the importer should map the `dbs.userId` as owner when `space_members` lacks a row.
