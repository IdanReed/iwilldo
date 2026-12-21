# Fork test port

Which tests of the fork (`~/local/projects/Ido` @ `251ba447`, `apps/slices` and `apps/api`) were ported, where to, and why the rest were not. Filled in by M1 A-domain and M2 B3 (PLAN.md §5 "Fork tests to port first").

## Inventory (M0 R0 survey)

The table lists every test in the fork's `apps/slices/src` and `apps/api/src` (`*.test.ts`, property tests included) and every unit test in `apps/web/src`, at `it`/`test` level: 890 tests in 121 files. The Playwright specs in `apps/web/e2e` get one row per spec file (38 files) at the end. The statuses are **proposals** from the R0 survey; a track that ports a test changes its status to `ported` and puts the IWillDo test path in "Ported to".

How to read the table:

- **Fork test file**: `path:line` of the `it`/`test` call, relative to the fork root.
- **Test**: the enclosing `describe` path and the test name, joined with `›`. A parametrised test (`it.each`/`test.each`) is one row; its `%s`/`%j`/`$name` placeholders are left as written, so one row can stand for several cases (for example `dropRules.test.ts:216`, `search.test.ts:202`, `search.test.ts:575`).
- **Ported to**: the proposed IWillDo crate for a `port (proposed)` row (`domain`, `sync`, `store`, `server`, `core`, `migrate`).
- **Status**: `port (proposed)`; `skip` (no IWillDo counterpart); or `reference` (not ported as a test, but it pins down behaviour that a contract or another test should cover; the last column says what it informs).
- **Reason if skipped**: for a skip, the reason. For a port, an optional note; `adapt: …` says what changes because a cut feature or a different IWillDo model is involved (PLAN.md §0, §3). Such a port changes the fork test, so it needs a `docs/deviations.md` entry when it is ported.

### Counts

| Status | Tests (unit/integration) | E2E spec files |
|---|---|---|
| port (proposed) | 219 | 0 |
| reference | 42 | 20 |
| skip | 629 | 18 |
| **total** | **890** | **38** |

Proposed ports by crate: `domain` 94, `sync` 49, `server` 45, `core` 29, `migrate` 1, `store` 1.

Skips by reason: attachments 73, calendars 61, S3 backups 51, mindmaps 40, Google sign-in / password accounts 38, TickTick/Todoist import 35, Turso/tursod 34, password/email auth (email delivery, feedback) 31, Yjs rich text 23, comments 19, times/durations 19, fork sync v4 transport 19, JSON backup/restore 18, web multi-tab 18, telemetry 18, web-only UI 18, REST outside the ido-api subset 17, Redis/rate limiting 17, fork-internal storage migration 15, notes 14, HyperDB internals 13, fork deployment/config 12, fork per-user databases 5, backgrounds 4, DailyList/entry rows 4, viewer role 4, fork server-side OIDC flow 4, captcha 3, public links 1, week/month calendar views 1.

### PLAN §5 port-first families

| Family | Fork tests (proposed `port`) | Crate |
|---|---|---|
| Ordering | No dedicated order-key test exists in the fork: `fractional-indexing-jittered` (npm) is used untested in-repo, so the key tests come from Idid ADR 0004. Ordering is asserted inside: `projectTree.test.ts:115` (order token, then ID), `:304`, `:320`; `stashEntries.test.ts:198` (todo vs done ordering); `checklistItems.test.ts:74`, `:87` (where a newly done item goes); `selection.test.ts:134`, `:149`, `:163` (bulk drops keep order); `calendarModel.test.ts:231` (drop position in a day); `projects.test.ts:868`, `:893` (section reorder); `sectionsTasks.test.ts:417`, `:459`, `:668` (REST placement `first`/`last`/`before`/`after`). | domain, server |
| Drop rules | `dropRules.test.ts` (all 10); `projects.test.ts:601`, `:672`, `:746` (a stash entry dropped on a project task, section or project moves the task and unstashes it); `selection.test.ts:134`–`:202`; `lib/dnd/models.test.ts:72`–`:183` (eligibility for hover feedback). | domain, core |
| Entry merge | `entryMerge.test.ts`: 9 ported as `day`/`stash` register tests (`:270`, `:306`, `:448`, `:490`, `:538`, `:608`, `:657`, `:701`, `:770`); 4 entry-id/`taskId` tests are `reference`; 1 DailyList test is skipped. | sync |
| Templates and recurrence | `taskTemplates.test.ts` (all 15); `taskTime.test.ts:165`, `:215` (adapt: drop time); `assignees.test.ts:160`; `http/v1.test.ts:147`, `:187` (server-side generation). | domain, server |
| Assignees | `assignees.test.ts:134`, `:160`, `:197`, `:214`; `e2e/mcp.test.ts:346`; `memberProfiles.test.ts:13`, `:49`, `:54`. | domain, server |
| Trash | `trash.test.ts:170`, `:316`, `:333`; `changes.test.ts:449`, `:462`, `:483` (adapt: `trashed_at` register); `sync/maintenance.test.ts:118` (purge job); `e2e/mcp.test.ts:396`. | domain, sync, server |
| Search tokenizer | `search.test.ts:202`, `:220`, `:227` (tokenizer); also ranking and matching `:524`, `:533`, `:554`, `:566`, `:575`, highlights `:608`, index consistency `:384`, `:445`, `:505`. | domain |
| MCP tool behaviour and outline formatting | `e2e/mcp.test.ts:65`, `:104`, `:253`, `:278`, `:297`, `:313`, `:346`, `:396` (`:520`, comments, is skipped); `mcp/views.test.ts:43`. The outline format is asserted only through these end-to-end tests, so T4 (`wbd-diff`) and the M2 MCP snapshot tests carry most of it. | server |

Notes for the porting tracks:

- `sectionsTasks.test.ts:626` (the REST services refuse to create, move or delete inbox sections) and `mindmaps.test.ts:841` (a slice test where the inbox's last section *was* deleted and the next creation makes a fresh one) disagree about whether the inbox's sections can be deleted. The inbox rules need one decision in the M1 contract.
- `projects.test.ts:601`/`:672`/`:746`: dropping a **stash entry** on a project, section or project task moves the task there **and removes it from the stash**. That is a drop rule, not scheduling, so it doesn't contradict "scheduling never unstashes" (PLAN §5), but the contract should state it.
- The `reference` rows in `sync/actions.test.ts` (restore with a cursor behind the server, echo suppression, restore over a tombstone) describe the fork's v4 protocol; PLAN §3 replaces them with `server_id`/dataset id and "`deleted` is never resurrected". `changes.test.ts:410` records the fork's restore-by-reinsert, which IWillDo's `trashed_at` register replaces.
- `creatorBackfill.test.ts:50` is the only proposed `migrate` port: rows without `createdBy` get the space owner. The `richText.test.ts` Markdown rows are `reference` for `migrate` in case the importer must render `titleDoc`/`contentDoc` to Markdown rather than read `title`/`content`.
- Order: `apps/slices`, then `apps/api`, then `apps/web/src`, each by path and line; the e2e spec files come last.

## Table

| Fork test file | Test | Ported to | Status | Reason if skipped |
|---|---|---|---|---|
| `apps/slices/src/common/changes.property.test.ts:550` | mergeChanges properties › converges to the same state in every arrival order | `crates/sync/tests/replica_props.rs::apply_order_does_not_matter` | ported | adapt: per-field LWW registers (PLAN §3 invariants) |
| `apps/slices/src/common/changes.property.test.ts:554` | mergeChanges properties › merges a whole batch like the same uploads one by one | `crates/sync/tests/replica_props.rs::batch_matches_one_by_one`, `crates/store/tests/server.rs::a_batch_merges_like_the_same_changes_one_by_one` | ported | adapt: per-field LWW registers (PLAN §3 invariants) |
| `apps/slices/src/common/changes.property.test.ts:558` | mergeChanges properties › performs no writes when any received upload is replayed | `crates/sync/tests/replica_props.rs::duplicated_and_redelivered_changes_are_idempotent` | ported | adapt: per-field LWW registers (PLAN §3 invariants) |
| `apps/slices/src/common/changes.property.test.ts:562` | mergeChanges properties › keeps lifecycle clocks at their maximum and picks each field's winning write | `crates/sync/tests/replica_props.rs::each_register_holds_its_winning_write` | ported | adapt: per-field LWW registers (PLAN §3 invariants) |
| `apps/slices/src/common/changes.property.test.ts:566` | mergeChanges properties › settles replicas exchanging states in any order on one entity | `crates/sync/tests/replica_props.rs::gossiping_replicas_settle` | ported | adapt: per-field LWW registers (PLAN §3 invariants) |
| `apps/slices/src/common/changes.test.ts:410` | restoring deleted entities › records a local insert of a deleted id as a restore |  | reference | fork restores by re-inserting a deleted id; IWillDo restore clears `trashed_at` |
| `apps/slices/src/common/changes.test.ts:449` | restoring deleted entities › converges on the restored row in every arrival order | `crates/sync/tests/fork_port.rs::restore_converges_in_every_arrival_order` | ported | adapt: trash/restore as `trashed_at` register; a concurrent edit survives the restore (deviation trash-2) |
| `apps/slices/src/common/changes.test.ts:462` | restoring deleted entities › lets a later delete win over an earlier restore in either order | `crates/sync/tests/fork_port.rs::a_later_trash_or_delete_beats_an_earlier_restore` | ported | adapt: trash/restore as `trashed_at` register |
| `apps/slices/src/common/changes.test.ts:483` | restoring deleted entities › performs no writes when a restore is replayed | `crates/sync/tests/fork_port.rs::replaying_a_restore_writes_nothing` | ported | adapt: trash/restore as `trashed_at` register |
| `apps/slices/src/common/changes.test.ts:495` | immutable change rows › copies field clocks before recording an update |  | skip | HyperDB internals |
| `apps/slices/src/common/changes.test.ts:543` | local change tracking › updates a frozen persisted change without mutating it |  | skip | HyperDB internals |
| `apps/slices/src/common/changes.test.ts:570` | local change tracking › merges first edits of a row that predates its change record |  | skip | fork-internal storage migration |
| `apps/slices/src/common/changes.test.ts:649` | local change tracking › merges differing legacy rows the same way in either order |  | skip | fork-internal storage migration |
| `apps/slices/src/common/changes.test.ts:728` | rival creation merge › basic: earlier creator's title preserved when later creator merges in | `crates/sync/tests/fork_port.rs::rival_generations_converge_in_either_order` | ported | adapt: rival creations only come from deterministic generation (equal stamps, broken by value; deviation sync-2) |
| `apps/slices/src/common/changes.test.ts:769` | rival creation merge › symmetry: incoming earlier creator wins over local later creator | `crates/sync/tests/fork_port.rs::rival_generations_converge_in_either_order` | ported | adapt: as :728 (deviation sync-2) |
| `apps/slices/src/common/changes.test.ts:809` | rival creation merge › the later creator's edit beats the earlier creator's default | `crates/sync/tests/fork_port.rs::an_edit_beats_a_rival_creation_default` | ported | adapt: a real edit beats a generated value (`Hlc::generated`) |
| `apps/slices/src/common/changes.test.ts:881` | rival creation merge › keeps a field only the later creator set | `crates/sync/tests/fork_port.rs::a_field_only_one_creator_set_is_kept` | ported | rival creation of one id |
| `apps/slices/src/common/changes.test.ts:919` | rival creation merge › keeps both creators' edits in either arrival order | `crates/sync/tests/fork_port.rs::both_creators_edits_are_kept_in_either_order` | ported | adapt: per-register LWW, so the later creation's registers beat an earlier edit (deviation sync-2) |
| `apps/slices/src/common/changes.test.ts:953` | rival creation merge › delete still wins regardless of creation order | `crates/sync/tests/fork_port.rs::delete_wins_regardless_of_creation_order` | ported |  |
| `apps/slices/src/common/changes.test.ts:1017` | rival creation merge › local delete tombstone wins over incoming stale update | `crates/sync/tests/fork_port.rs::a_tombstone_wins_over_a_newer_update` | ported |  |
| `apps/slices/src/common/changes.test.ts:1083` | rival creation merge › rejects an incoming recreation after a local tombstone | `crates/sync/tests/fork_port.rs::a_recreation_after_a_tombstone_is_rejected` | ported |  |
| `apps/slices/src/common/changes.test.ts:1139` | rival creation merge › an incoming tombstone deletes an invalid local recreation | `crates/sync/tests/fork_port.rs::an_incoming_tombstone_deletes_newer_local_edits` | ported |  |
| `apps/slices/src/common/changes.test.ts:1208` | rival creation merge › new entity from remote inserts normally when no local record exists | `crates/sync/tests/fork_port.rs::a_new_remote_entity_is_inserted_as_is` | ported |  |
| `apps/slices/src/common/changes.test.ts:1239` | rival creation merge › republishes an already stored row when its change record is new |  | skip | HyperDB internals |
| `apps/slices/src/common/changes.test.ts:1290` | rival creation merge › merges repeated records for one entity against the planned state | `crates/sync/tests/fork_port.rs::a_create_and_its_tombstone_in_one_batch` | ported |  |
| `apps/slices/src/common/changes.test.ts:1332` | rival creation merge › merges updates of one creation by field (same createdAt) | `crates/sync/tests/fork_port.rs::an_update_of_a_shared_creation_is_not_dropped` | ported |  |
| `apps/slices/src/common/changes.test.ts:1400` | rival creation merge › merges and reads large changesets in select-sized chunks |  | reference | informs store: chunk large changesets under SQLite variable limits |
| `apps/slices/src/common/changes.test.ts:1471` | rival creation merge › returns requester changes so server-merged state is not skipped | `server` | port (proposed) | adapt: a pull returns the server-merged state of the requester's own changes |
| `apps/slices/src/common/changes.test.ts:1522` | rival creation merge › continues after the full cursor when changes share an updatedAt |  | reference | IWillDo cursors are monotonic `seq`, so equal-stamp ties can't skip rows |
| `apps/slices/src/common/changes.test.ts:1566` | idempotent merge retries › performs no writes when create, update, or delete inputs are replayed | `crates/sync/tests/fork_port.rs::replayed_create_update_and_delete_write_nothing` | ported |  |
| `apps/slices/src/common/changes.test.ts:1696` | idempotent merge retries › converges monotonically when changes arrive in different orders | `crates/sync/tests/fork_port.rs::causal_and_reverse_orders_converge` | ported |  |
| `apps/slices/src/common/changes.test.ts:1783` | idempotent merge retries › chooses the same tombstone for concurrent deletes | `crates/sync/tests/fork_port.rs::concurrent_deletes_keep_the_newest_tombstone` | ported |  |
| `apps/slices/src/common/changes.test.ts:1840` | idempotent merge retries › uses clientId to break ties between deletes with equal timestamps | `crates/sync/tests/fork_port.rs::equal_clock_deletes_break_by_node` | ported | adapt: the HLC's node breaks equal clocks |
| `apps/slices/src/common/changes.test.ts:1893` | idempotent merge retries › does not rebroadcast a creation whose response was lost | `crates/store/tests/server.rs::replays_mint_no_seq_and_resend_nothing` | ported | adapt: a replayed push mints no `seq` and is not re-broadcast |
| `apps/slices/src/common/changes.test.ts:1946` | idempotent merge retries › does not mint a new server clock when replaying an update | `crates/store/tests/server.rs::replays_mint_no_seq_and_resend_nothing` | ported | adapt: as :1893 |
| `apps/slices/src/common/changes.test.ts:2020` | idempotent merge retries › does not mint a new server clock when replaying a deletion | `crates/store/tests/server.rs::replays_mint_no_seq_and_resend_nothing` | ported | adapt: as :1893 |
| `apps/slices/src/common/changes.test.ts:2064` | idempotent merge retries › ignores an incoming update already superseded by local state | `crates/sync/tests/fork_port.rs::a_superseded_update_is_ignored` | ported |  |
| `apps/slices/src/common/changes.test.ts:2134` | idempotent merge retries › ignores a live change that arrives without its row | `crates/sync/tests/materialize.rs::a_change_without_its_creation_materialises_nothing` | ported | adapt: the register is kept (its creation may arrive later) but materialises nothing until `created_at` and the required registers exist |
| `apps/slices/src/common/changes.test.ts:2263` | rich text fields › unions concurrent doc edits with restore clock %s |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2287` | rich text fields › replaces documents from an older restore clock %s in either arrival order |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2313` | rich text fields › keeps restored text without an older document when the restored doc is %s |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2337` | rich text fields › performs no writes when the merged state is replayed |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2378` | rich text fields › applies a newer text-only write from an older client as a doc edit |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2391` | rich text fields › merges an older client's text edit with concurrent doc edits |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2405` | rich text fields › performs no writes when an older client's text edit is replayed |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2431` | rich text fields › treats a malformed incoming doc as missing |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/changes.test.ts:2443` | rich text fields › drops a malformed doc arriving for %s |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/hlc.test.ts:14` | hybrid logical clock › canonicalizes legacy timestamps without losing actor suffixes |  | skip | IWillDo HLCs are typed `(wall_ms, counter, node)`; there is no string format to canonicalise |
| `apps/slices/src/common/hlc.test.ts:20` | hybrid logical clock › orders physical, logical, and actor components | `crates/sync/tests/fork_port.rs::hlc_orders_wall_counter_then_node` | ported |  |
| `apps/slices/src/common/hlc.test.ts:28` | hybrid logical clock › ticks after remote time even when the wall clock is behind | `crates/sync/tests/fork_port.rs::hlc_ticks_after_remote_time` | ported |  |
| `apps/slices/src/common/hlc.test.ts:42` | hybrid logical clock › remains monotonic when wall time moves backwards | `crates/sync/tests/fork_port.rs::hlc_is_monotonic_when_wall_time_goes_back` | ported |  |
| `apps/slices/src/common/hlc.test.ts:51` | hybrid logical clock › moves physical time forward when the logical field overflows |  | skip | contract: `HlcClock` saturates its u32 counter (`hlc.rs` `counter_saturates_instead_of_overflowing`) instead of moving wall time forward (deviation hlc-1) |
| `apps/slices/src/common/hlc.test.ts:64` | hybrid logical clock › calibrates a wall clock that is two hours %s |  | skip | no clock calibration: `HlcClock` takes the shell's wall time and the server bounds drift to 1 day (deviation hlc-2) |
| `apps/slices/src/common/hlc.test.ts:85` | hybrid logical clock › uses monotonic elapsed time after wall-clock correction |  | skip | no clock calibration (deviation hlc-2) |
| `apps/slices/src/common/hlc.test.ts:105` | hybrid logical clock › continues after a persisted high-water mark on restart | `crates/sync/tests/fork_port.rs::hlc_continues_after_a_persisted_high_water_mark`, `crates/store/tests/device.rs::load_never_returns_a_clock_behind_a_stored_stamp` | ported | persisted high-water mark |
| `apps/slices/src/common/hlc.test.ts:124` | hybrid logical clock › orders disconnected edits by calibrated elapsed server time |  | skip | no clock calibration (deviation hlc-2) |
| `apps/slices/src/common/richText.test.ts:32` | rich text markdown › round-trips content %j |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:50` | rich text markdown › keeps extra blank lines in %j as empty paragraphs |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:63` | rich text markdown › keeps title %j as one inline line |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:82` | rich text markdown › moves whitespace out of emphasis so it stays parseable |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:99` | rich text markdown › ends literal links before a backtick |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:121` | rich text markdown › links bare www. addresses securely and keeps them bare |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:131` | rich text markdown › keeps reference-style link definitions as text |  | reference | cut: Yjs; informs migrate if it must render `*Doc` states to Markdown |
| `apps/slices/src/common/richText.test.ts:147` | rich text markdown › reads attachment images as inline nodes and other images as links |  | skip | cut: attachments |
| `apps/slices/src/common/richText.test.ts:177` | rich text markdown › renders plain text without markdown syntax | `crates/domain/src/search/plain.rs` (unit) | ported | the Markdown → plain text step search indexes |
| `apps/slices/src/common/richText.test.ts:191` | rich text docs › removes attachment references and keeps concurrent typing |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:208` | rich text docs › seeds the same markdown into identical documents |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:218` | rich text docs › merges concurrent edits from both sides |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:233` | rich text docs › keeps the exact bytes of a state that already contains the other |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:245` | rich text docs › picks one encoding for semantically equal states |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:255` | rich text docs › merges a text write %j → %j with concurrent typing in the same line |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:286` | rich text docs › edits a changed paragraph in place, keeping concurrent typing in it |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:300` | rich text docs › replaces markdown without dropping concurrent edits elsewhere |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/richText.test.ts:317` | rich text docs › keeps concurrent edits around a restructured paragraph |  | skip | cut: Yjs rich text |
| `apps/slices/src/common/syncProtocol.test.ts:9` | sync protocol version › accepts only version 16 |  | reference | informs the IWillDo `api_version` gate |
| `apps/slices/src/common/syncProtocol.test.ts:30` | sync protocol version › provides machine-readable compatibility data |  | reference | informs the IWillDo `api_version` gate |
| `apps/slices/src/common/syncV4Migration.test.ts:126` | sync v4 clock migration › seeds the clock from persisted sync state when no changes remain |  | skip | fork-internal storage migration |
| `apps/slices/src/common/syncV4Migration.test.ts:151` | sync v4 clock migration › upgrades the persistent pre-v4 indexes without hiding equal-clock rows |  | skip | fork-internal storage migration |
| `apps/slices/src/space/assignees.test.ts:134` | task assignees › gives a task its project's owner when first scheduled, unless one was chosen | `crates/domain/tests/assignees.rs::a_task_gets_its_projects_owner_when_first_scheduled_unless_one_was_chosen` | ported |  |
| `apps/slices/src/space/assignees.test.ts:160` | task assignees › gives generated tasks the template's assignee, or else the project's owner | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/assignees.test.ts:197` | task assignees › keeps the assignee when a task becomes a template and back | `domain` | port (proposed) | waits for A-domain-rec: `convert_to_template` validates the rule with `recurrence::validate_rule` (template → task half is in `crates/domain/tests/queries.rs`) |
| `apps/slices/src/space/assignees.test.ts:214` | task assignees › assigns and clears every selected task and template | `crates/domain/tests/assignees.rs::assigns_and_clears_every_selected_task_and_template` | ported | bulk assign: tasks via `update_tasks`, templates via `update_template` |
| `apps/slices/src/space/assignees.test.ts:232` | task assignees › round-trips assignees and project owners through a backup |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/attachments.test.ts:274` | attachments › %s validates explicit covers after linking inline images |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:369` | attachments › backups preserve selected, cleared, and unset %s covers |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:412` | attachments › rejects files over 50 MB |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:429` | attachments › rejects IDs that inline references cannot name |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:434` | attachments › an inline reference lists the file under the item |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:469` | attachments › the first inline image becomes the cover until the user clears it |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:526` | attachments › removing from an item strips inline references and keeps the file |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:568` | attachments › deleting a file removes it from every item and description |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:587` | attachments › converting a task to a note keeps its files |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:606` | attachments › copied items list the same files |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:625` | attachments › a topic's files follow it through copies, conversions, and removal |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:709` | attachments › a cover that lost its link converts either way, without the cover |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:743` | attachments › a file listed on a topic removed elsewhere is unused, not in trash |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:775` | attachments › the central topic takes files before its row syncs |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:799` | attachments › a cleared topic that lists a file is kept |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:823` | attachments › trash keeps links until it is emptied |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:857` | attachments › deleting a file removes it from items in the trash |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:881` | attachments › generated tasks list their template's files |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:923` | attachments › replicas linking the same file to an item create the same link |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:958` | attachments › deleting items for good removes their links |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:969` | attachments › backups carry files and their links |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:989` | attachments › backups skip file rows a client could not have written |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1010` | attachments › an image's size is filled in once and survives backups |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1057` | attachments › backups keep files whose size is invalid, without the size |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1080` | attachments › a file's siblings are the files of the item listing it |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1098` | attachments › files used as backgrounds stay listed |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1128` | attachments › a background ID is the image its surface shows |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1155` | attachments › a surface's background is its last background link |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1192` | attachments › the timeline can show the photo of the day, and only the timeline |  | skip | cut: backgrounds/photo of the day |
| `apps/slices/src/space/attachments.test.ts:1251` | attachments › any surface can show a preset by ID, and backups keep it |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1289` | attachments › backgrounds showing an uploaded preset move to its preset ID once |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1346` | attachments › the default background fills only an empty timeline |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1379` | attachments › a background keeps its panel opacity when its image is replaced |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1423` | attachments › backgrounds are listed under their surface and go with it |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1476` | attachments › backups restore backgrounds, the inbox's included |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1519` | attachments › adding, listing, and deleting files are not undo steps |  | skip | cut: attachments |
| `apps/slices/src/space/attachments.test.ts:1550` | attachments › undoing a conversion brings the item's files back |  | skip | cut: attachments |
| `apps/slices/src/space/backup.test.ts:55` | space backup compatibility › preserves DailyLists omitted from a replacement backup |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:85` | space backup compatibility › upserts canonical DailyLists already present during backup load |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:116` | space backup compatibility › normalizes the legacy category shape |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:159` | space backup compatibility › keeps the new format semantically unchanged |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:170` | space backup compatibility › normalizes the legacy daily entry key |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:194` | space backup compatibility › prefers the new daily entry key when both keys are present |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:217` | space backup compatibility › keeps only the latest legacy entry per task |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:322` | space backup compatibility › exports only the canonical daily entry key |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/backup.test.ts:341` | space backup compatibility › round-trips notes and loads backups without them |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/checklistItems.test.ts:74` | checklist item state ordering › moves a newly done item before the first existing done item | `crates/domain/tests/ordering.rs::a_newly_done_item_goes_before_the_first_done_item` | ported |  |
| `apps/slices/src/space/checklistItems.test.ts:87` | checklist item state ordering › moves a newly done item to the bottom when there are no done siblings | `crates/domain/tests/ordering.rs::a_newly_done_item_goes_to_the_bottom_without_done_siblings` | ported |  |
| `apps/slices/src/space/checklistItems.test.ts:100` | ignores an editor save after its checklist item was deleted | `crates/domain/tests/ordering.rs::an_edit_after_the_item_was_deleted_is_ignored` | ported | adapt: plain text; an edit to a deleted (tombstoned) item is a no-op |
| `apps/slices/src/space/comments.test.ts:166` | comments › keep markdown and doc in step and list oldest first |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:194` | comments › comments made at the same moment list by ID |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:202` | comments › need text and an item that takes comments |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:237` | comments › follow an item through conversions that replace its ID |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:276` | comments › stay with trashed items until the trash is emptied |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:289` | comments › go with items deleted for good |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:300` | comments › a topic's comments move to the item it becomes or go with it |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:346` | comments › replies stay one level deep and go with their comment |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:381` | comments › a text change marks a comment edited |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:409` | comments › a comment lists the files its text references |  | skip | cut: comments |
| `apps/slices/src/space/comments.test.ts:474` | comments › backups carry comments, including those of trashed items |  | skip | cut: comments |
| `apps/slices/src/space/creatorBackfill.test.ts:50` | creator backfill › gives the owner every row that has no creator, once | `migrate` | port (proposed) | rows without a creator get the space owner |
| `apps/slices/src/space/dailyLists.test.ts:67` | dailyListIdsByDates › gets daily list ids for date strings in bulk |  | reference | deterministic DailyList ids; informs migrate (`daily_lists.date`) |
| `apps/slices/src/space/dailyLists.test.ts:88` | dailyListIdsByDates › returns ids only for daily lists matching the requested dates |  | reference | deterministic DailyList ids; informs migrate |
| `apps/slices/src/space/dailyLists.test.ts:114` | dailyListIdsByDates › matches ids used by created daily lists |  | reference | deterministic DailyList ids; informs migrate |
| `apps/slices/src/space/dailyLists.test.ts:135` | dailyListIdsByDates › does not delete deterministic DailyLists through the model command |  | skip | no DailyList/entry rows in IWillDo (day/stash are task registers, PLAN §3) |
| `apps/slices/src/space/dailyLists.test.ts:154` | undo › keeps the DailyList an undone schedule created |  | skip | no DailyList/entry rows in IWillDo (day/stash are task registers, PLAN §3) |
| `apps/slices/src/space/dropRules.test.ts:216` | drop eligibility › checks section project membership for %s in UI metadata and DB selectors | `crates/domain/tests/drop_rules.rs::checks_section_project_membership` | ported | adapt: one `can_drop` on current rows (no separate UI metadata) |
| `apps/slices/src/space/dropRules.test.ts:249` | drop eligibility › rejects each appearance in its existing %s container | `crates/domain/tests/drop_rules.rs::rejects_each_appearance_in_its_existing_container` | ported | adapt: notes cut |
| `apps/slices/src/space/dropRules.test.ts:281` | drop eligibility › revalidates membership in %s before removing a stash entry | `crates/domain/tests/drop_rules.rs::revalidates_membership_before_removing_a_stash_entry` | ported |  |
| `apps/slices/src/space/dropRules.test.ts:345` | drop eligibility › accepts the supported sources for %s in both UI metadata and DB selectors | `crates/domain/tests/drop_rules.rs::accepts_the_supported_sources` | ported | adapt: notes cut; projects and days are not drag sources (tree moves are `move_tree_node`) |
| `apps/slices/src/space/dropRules.test.ts:372` | drop eligibility › keeps stash unwrapping in the app action rather than advertising it in raw item handlers | `crates/domain/tests/drop_rules.rs::judges_a_stash_row_leaving_the_stash_as_its_task` | ported | adapt: no raw item handlers; `can_drop` judges a stash row leaving the stash as its task |
| `apps/slices/src/space/dropRules.test.ts:412` | drop eligibility › accepts only todo tasks and entries in the virtual stash | `crates/domain/tests/drop_rules.rs::accepts_only_todo_tasks_and_entries_in_the_stash` | ported |  |
| `apps/slices/src/space/dropRules.test.ts:433` | drop eligibility › rejects self drops, including another appearance of the same task | `crates/domain/tests/drop_rules.rs::rejects_self_drops_and_other_appearances_of_the_same_task` | ported |  |
| `apps/slices/src/space/dropRules.test.ts:442` | drop eligibility › restricts a checklist container to checklist items | `crates/domain/tests/drop_rules.rs::restricts_a_checklist_container_to_checklist_items` | ported |  |
| `apps/slices/src/space/dropRules.test.ts:457` | drop eligibility › rejects missing rows and entries whose underlying task is missing | `crates/domain/tests/drop_rules.rs::rejects_missing_rows` | ported | adapt: entries are task appearances (`DayEntry(task)`), so an orphan entry is a missing task; trashed tasks are missing rows |
| `apps/slices/src/space/dropRules.test.ts:484` | drop eligibility › revalidates when %s becomes done during a drag and preserves the stash entry | `crates/domain/tests/drop_rules.rs::revalidates_when_a_task_becomes_done_during_a_drag` | ported |  |
| `apps/slices/src/space/entryMerge.test.ts:176` | entry conflict merge › converges concurrent DailyList creation without delete/recreate writes |  | skip | no DailyList/entry rows in IWillDo (day/stash are task registers, PLAN §3) |
| `apps/slices/src/space/entryMerge.test.ts:270` | entry conflict merge › replaces an older task entry before the uniqhash insert | `crates/sync/tests/fork_port.rs::a_newer_schedule_replaces_the_day` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:306` | entry conflict merge › tombstones an older incoming duplicate and keeps the current entry | `crates/sync/tests/fork_port.rs::an_older_schedule_loses` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:348` | entry conflict merge › allows a fresh entry id after the previous id was tombstoned |  | reference | entry-id lifecycle; no entry rows in IWillDo |
| `apps/slices/src/space/entryMerge.test.ts:393` | entry conflict merge › revives a tombstoned entry id only through a newer restore |  | reference | entry-id lifecycle; no entry rows in IWillDo |
| `apps/slices/src/space/entryMerge.test.ts:448` | entry conflict merge › resolves duplicates split across changesets before inserting | `crates/sync/tests/fork_port.rs::two_schedules_in_one_batch_keep_the_newer` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:490` | entry conflict merge › merges repeated records for the same entry across changesets | `crates/sync/tests/fork_port.rs::a_schedule_and_its_unschedule_in_one_batch` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:538` | entry conflict merge › uses entry id as a deterministic creation-time tie-breaker | `crates/sync/tests/fork_port.rs::equal_clock_schedules_break_deterministically` | ported | adapt: equal clocks break by node, equal stamps by value (no entry ids) |
| `apps/slices/src/space/entryMerge.test.ts:564` | entry conflict merge › keeps taskId immutable when merging an update to an existing id |  | reference | entry `taskId` immutability; no entry rows in IWillDo |
| `apps/slices/src/space/entryMerge.test.ts:593` | entry conflict merge › rejects changing taskId through the update action |  | reference | entry `taskId` immutability; no entry rows in IWillDo |
| `apps/slices/src/space/entryMerge.test.ts:608` | entry conflict merge › allows one daily and one stash entry for the same task | `crates/sync/tests/fork_port.rs::a_task_has_one_day_and_independently_one_stash` | ported | at most one day and independently one stash per task |
| `apps/slices/src/space/entryMerge.test.ts:657` | entry conflict merge › does not write when a winning replacement is delivered again | `crates/sync/tests/fork_port.rs::a_winning_schedule_redelivered_writes_nothing` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:701` | entry conflict merge › reuses a losing tombstone without writing on redelivery | `crates/sync/tests/fork_port.rs::a_losing_schedule_redelivered_writes_nothing` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryMerge.test.ts:770` | entry conflict merge › satisfies the replay fixed-point property across generated conflicts | `crates/sync/tests/fork_port.rs::day_and_stash_replays_are_fixed_points` | ported | adapt: entry rows become the task's `day`/`stash` composite registers |
| `apps/slices/src/space/entryStorageMigration.test.ts:133` | entry storage migration › copies legacy rows and rewrites sync metadata without deleting legacy rows |  | skip | fork-internal storage migration |
| `apps/slices/src/space/entryStorageMigration.test.ts:200` | entry storage migration › migrates a large entry store in one guarded startup pass |  | skip | fork-internal storage migration |
| `apps/slices/src/space/entryStorageMigration.test.ts:239` | entry storage migration › assigns deterministic entry ids, task references, and rewrites sync state |  | skip | fork-internal storage migration |
| `apps/slices/src/space/externalEvents.test.ts:110` | expandExternalEvent › expands a zoned series across DST with excluded and moved instances |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:129` | expandExternalEvent › returns only occurrences overlapping the range |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:140` | expandExternalEvent › places all-day and floating events in the device's zone |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:178` | expandExternalEvent › resolves an IANA TZID sent without a VTIMEZONE |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:193` | expandExternalEvent › ends an event in its DTEND zone when it differs from DTSTART's |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:229` | expandExternalEvent › expands nothing for a rule ical.js refuses |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:242` | expandExternalEvent › skips cancelled series and cancelled instances |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:273` | expandExternalEvent › expands an unbounded series far into the future |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:293` | expandExternalEvent › shows an instance moved far before its original date |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:328` | expandExternalEvent › expands years-old dense series near the requested range |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:350` | expandExternalEvent › matches a full expansion when skipping ahead: %s |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:410` | invitations › reads the owner's reply per instance |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:427` | invitations › marks tentative and free events |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:446` | invitations › hides declined instances from the range |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:515` | externalEventDetails › reads the description as text and finds the meeting link |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:569` | externalEventDetails › lists each guest address once |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:622` | externalEventSeriesBounds › pads a single event |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:634` | externalEventSeriesBounds › ends a counted series at its last occurrence |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:647` | externalEventSeriesBounds › treats a rule without UNTIL or COUNT as unbounded |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:656` | externalEventSeriesBounds › starts an unbounded series at an instance moved before it |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:673` | externalEventSeriesBounds › rejects resources without a usable event |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:689` | externalEventSeriesBounds › ignores an override that belongs to another UID |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:752` | applyExternalCalendar › stores only primitive values, as synced rows must |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:775` | applyExternalCalendar › mirrors the source and rewrites nothing when it is unchanged |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:852` | applyExternalCalendar › finds short, multi-day and repeating events overlapping a range |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:898` | applyExternalCalendar › lists every resource of a calendar larger than one read page |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:914` | applyExternalCalendar › keeps an event's id by UID when its resource path changes |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:940` | applyExternalCalendar › keeps the stored resource when two resources share a UID |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:973` | applyExternalCalendar › removes calendars that are no longer kept, with their events |  | skip | cut: calendars |
| `apps/slices/src/space/externalEvents.test.ts:1007` | applyExternalCalendar › survives a backup load |  | skip | cut: calendars |
| `apps/slices/src/space/importer/ticktick.test.ts:76` | parseCSV › parses simple unquoted fields |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:84` | parseCSV › handles quoted fields with commas |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:89` | parseCSV › handles quoted fields with newlines |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:95` | parseCSV › handles escaped quotes inside quoted fields |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:102` | parseTickTickCSV › imports a single task into the correct project and section |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:128` | parseTickTickCSV › creates one project per unique (folder, list) pair titled 'Folder/List' |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:158` | parseTickTickCSV › maps Status=0 to todo, Status=1 to done, Status=2 to done |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:189` | parseTickTickCSV › imports active recurring task as TaskTemplate |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:209` | parseTickTickCSV › imports completed recurring task as a done Task (not a template) |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:224` | parseTickTickCSV › populates task content from the Content column |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:235` | parseTickTickCSV › preserves relative order from TickTick Order column within a section |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:255` | parseTickTickCSV › creates a daily list and entry for tasks with a due date |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:281` | parseTickTickCSV › falls back to start date if due date is absent |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:293` | parseTickTickCSV › deduplicates daily lists when multiple tasks share the same due date |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:305` | parseTickTickCSV › does not create a entry for recurring active tasks |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/importer/ticktick.test.ts:319` | parseTickTickCSV › handles quoted fields with commas and newlines in task title/content |  | skip | cut: TickTick/Todoist import |
| `apps/slices/src/space/memberProfiles.test.ts:13` | keeps one row per member with their current email, name, and color | `server` | port (proposed) | server-owned profile rows |
| `apps/slices/src/space/memberProfiles.test.ts:49` | names a member by their email's local part until they pick a name | `crates/domain/tests/projects.rs::names_a_member_by_the_local_part_of_their_email` | ported | `query::default_member_name` |
| `apps/slices/src/space/memberProfiles.test.ts:54` | keeps one row per agent with its current name | `server` | port (proposed) | server-owned profile rows |
| `apps/slices/src/space/mindmaps.test.ts:210` | buildMindmapTree › repairs orphans, cycles and missing tasks the same way in any order |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:238` | buildMindmapTree › a node linking a task and a note shows whichever exists, task first |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:253` | mindmaps › the center topic is a node; the map's name is plain text and falls back to it |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:300` | mindmaps › the center topic cannot move, go away, convert or get siblings |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:340` | mindmaps › floating roots keep their point, grow both sides and can join the tree |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:402` | mindmaps › a map without its root row shows an empty center topic that edits into a row |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:420` | mindmaps › a task can sit on several nodes of one map |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:461` | mindmaps › new main branches alternate sides |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:480` | mindmaps › moves keep sibling order and refuse to enter their own subtree |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:555` | mindmaps › pasting copies, moves, or rebuilds nodes from another map |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:681` | mindmaps › pasted text reads as an outline: %s |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:707` | mindmaps › a pasted outline becomes topics under the target |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:755` | mindmaps › placed items keep their order, each on a new node |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:800` | mindmaps › removing a node removes its subtree but keeps the tasks |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:841` | mindmaps › creates a fresh inbox section when the last one was deleted | `crates/domain/tests/projects.rs::a_task_without_a_section_recreates_the_inbox_section` | ported | adapt: mindmap half cut; the inbox section can't be deleted (del-1), so: a missing inbox section is re-created by the next task without a section, and a fresh one replaces a tombstoned id |
| `apps/slices/src/space/mindmaps.test.ts:878` | mindmaps › new tasks, notes and converted topics go to the chosen project or the inbox |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1062` | mindmaps › a note node survives trash and task conversion, and unlinks to a topic |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1120` | mindmaps › a topic's description follows it through copies and conversions |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1170` | mindmaps › a topic's author stays its creator when it becomes a task or note |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1194` | mindmaps › a cleared topic is discarded only when nothing else is in it |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1229` | mindmaps › unlinking a node whose task is gone keeps the note it shows |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1243` | mindmaps › a selection converts to one kind, new items in map order |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1296` | mindmaps › trashing a task lifts its children and restoring brings it back |  | skip | cut: mindmaps |
| `apps/slices/src/space/mindmaps.test.ts:1333` | mindmaps › backups keep mindmaps, and deleting a map keeps its tasks |  | skip | cut: mindmaps |
| `apps/slices/src/space/notes.test.ts:67` | notes › records who created a task and keeps it across conversions | `crates/domain/tests/projects.rs::records_who_created_a_task` | ported | adapt: note conversions cut; creator stamping, copies take the copier; template → task keeps the creator (`queries.rs`); task → template waits for A-domain-rec (`validate_rule`) |
| `apps/slices/src/space/notes.test.ts:102` | notes › converts a task to a note in place, dropping schedule, stash and checklist |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:161` | notes › converts a done task to a note that shows in its section |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:176` | notes › converts a note back to a todo task in place |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:203` | notes › converts to the new ID the caller chose |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:229` | notes › orders notes among section tasks |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:248` | notes › moves a note dropped onto a task in another section |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:283` | notes › creates an empty note %s a section item |  | skip | cut: notes |
| `apps/slices/src/space/notes.test.ts:317` | notes › creates %s an item in the section it was moved out of |  | skip | `ops::Position` anchors must be in the destination list (REST semantics, ADR 0002); the fork web's case (focus kept on a row that just left its section) is the core's focus rule (M2) |
| `apps/slices/src/space/notes.test.ts:366` | notes › deletes notes with their section |  | skip | cut: notes |
| `apps/slices/src/space/projectSectionStorageMigration.test.ts:167` | ProjectSection storage migration › copies legacy sections and rewrites dependent rows and sync metadata |  | skip | fork-internal storage migration |
| `apps/slices/src/space/projectSectionStorageMigration.test.ts:249` | ProjectSection storage migration › migrates a large store in one guarded startup pass |  | skip | fork-internal storage migration |
| `apps/slices/src/space/projectTree.test.ts:90` | buildProjectTree › repairs orphans, cycles and inbox parents the same way in any order | `crates/domain/tests/project_tree.rs::repairs_orphans_cycles_and_inbox_parents_the_same_way_in_any_order` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:115` | buildProjectTree › orders folders and projects under one parent by order token, then ID | `crates/domain/tests/project_tree.rs::orders_folders_and_projects_under_one_parent_by_key_then_id` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:129` | project tree actions › puts projects and folders created first above every sibling | `crates/domain/tests/project_tree.rs::puts_projects_and_folders_created_first_above_every_sibling` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:157` | project tree actions › appends new projects and folders after everything at the root | `crates/domain/tests/project_tree.rs::appends_new_projects_and_folders_after_everything_at_the_root` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:165` | project tree actions › moves nodes into parents and next to siblings | `crates/domain/tests/project_tree.rs::moves_nodes_into_parents_and_next_to_siblings` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:213` | project tree actions › refuses to move a node into itself or under the inbox | `crates/domain/tests/project_tree.rs::refuses_to_move_a_node_into_itself_or_under_the_inbox` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:258` | project tree actions › deleting a folder or project lifts its children into its place | `crates/domain/tests/project_tree.rs::deleting_a_folder_or_project_lifts_its_children_into_its_place` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:282` | project tree actions › backups keep folders and nesting |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/projectTree.test.ts:304` | project tree actions › moves next to siblings that share an order token | `crates/domain/tests/project_tree.rs::moves_next_to_siblings_that_share_an_order_key` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:320` | project tree actions › deletes a folder whose next sibling shares its order token | `crates/domain/tests/project_tree.rs::deletes_a_folder_whose_next_sibling_shares_its_order_key` | ported |  |
| `apps/slices/src/space/projectTree.test.ts:330` | project tree actions › moving out of a repaired cycle keeps the rest where it was shown | `crates/domain/tests/project_tree.rs::moving_out_of_a_repaired_cycle_keeps_the_rest_where_it_was_shown` | ported |  |
| `apps/slices/src/space/projects.test.ts:165` | project task stats cache › updates cached project counts from task changes | `crates/domain/tests/projects.rs::project_counts_follow_task_changes` | ported | adapt: derived counts are reads (`query::project_counts`), PLAN §3 |
| `apps/slices/src/space/projects.test.ts:192` | project task stats cache › rebuilds cached project counts from existing tasks | `crates/domain/tests/projects.rs::project_counts_follow_task_changes` | ported | adapt: derived counts are reads, so a rebuild is a read of loaded rows |
| `apps/slices/src/space/projects.test.ts:215` | project task stats cache › migrates cached project counts once from existing tasks |  | skip | fork-internal storage migration |
| `apps/slices/src/space/projects.test.ts:254` | project task stats cache › returns all projects with cached task counts in one selector | `crates/domain/tests/projects.rs::project_counts_count_todo_and_overdue_tasks` | ported | adapt: `query::project_counts` |
| `apps/slices/src/space/projects.test.ts:281` | project task stats cache › returns overdue project counts in the bulk stats selector | `crates/domain/tests/projects.rs::project_counts_count_todo_and_overdue_tasks` | ported | adapt: `query::project_counts` |
| `apps/slices/src/space/projects.test.ts:359` | project task stats cache › rebuilds scheduled todo cache from existing entries | `crates/domain/tests/projects.rs::project_counts_count_todo_and_overdue_tasks` | ported | adapt: `query::project_counts` over loaded rows |
| `apps/slices/src/space/projects.test.ts:408` | project task stats cache › migrates scheduled todo cache once from existing entries |  | skip | fork-internal storage migration |
| `apps/slices/src/space/projects.test.ts:487` | daily task counts cache › counts scheduled tasks on their day as they change | `crates/domain/tests/projects.rs::day_counts_follow_scheduled_tasks` | ported | adapt: `query::day_counts` |
| `apps/slices/src/space/projects.test.ts:531` | daily task counts cache › leaves counts alone when a task's title changes | `crates/domain/tests/projects.rs::day_counts_ignore_title_changes` | ported | adapt: counts are reads, unchanged by a title edit |
| `apps/slices/src/space/projects.test.ts:547` | daily task counts cache › stays exact when the same change is applied twice | `crates/domain/tests/projects.rs::day_counts_stay_exact_when_a_change_arrives_twice` | ported | adapt: a day write applied twice |
| `apps/slices/src/space/projects.test.ts:581` | daily task counts cache › migrates counts once from existing entries |  | skip | fork-internal storage migration |
| `apps/slices/src/space/projects.test.ts:601` | moving stashed tasks through app drops › treats a stash entry dropped on a project task as its task and removes it from stash | `crates/domain/tests/drop_rules.rs::a_stash_entry_dropped_on_a_project_task_moves_and_unstashes_it` | ported |  |
| `apps/slices/src/space/projects.test.ts:672` | moving stashed tasks through app drops › treats a stash entry dropped on a project section as its task and removes it from stash | `crates/domain/tests/drop_rules.rs::a_stash_entry_dropped_on_a_section_moves_and_unstashes_it` | ported |  |
| `apps/slices/src/space/projects.test.ts:746` | moving stashed tasks through app drops › treats a stash entry dropped on a project as its task and removes it from stash | `crates/domain/tests/drop_rules.rs::a_stash_entry_dropped_on_a_project_moves_and_unstashes_it` | ported |  |
| `apps/slices/src/space/projects.test.ts:868` | reordering project sections through app drops › places the dropped section before or after the target | `crates/domain/tests/drop_rules.rs::places_a_dropped_section_before_or_after_the_target` | ported |  |
| `apps/slices/src/space/projects.test.ts:893` | reordering project sections through app drops › ignores a section dropped onto another project's section | `crates/domain/tests/drop_rules.rs::ignores_a_section_dropped_onto_another_projects_section` | ported |  |
| `apps/slices/src/space/projects.test.ts:910` | project stash-aware timeline counts › excludes stashed tasks from the stash-aware not-done count only |  | skip | fork web timeline variant (todo count minus the shown days and the stash); IWillDo's sources show `query::project_counts`, and a view that needs a narrower count derives it from the lists it shows (M2 core) |
| `apps/slices/src/space/projects.test.ts:968` | project stash-aware timeline counts › excludes stashed tasks from the stash-aware overdue count only |  | skip | fork web timeline variant (overdue count minus the shown days and the stash); see `projects.test.ts:910` |
| `apps/slices/src/space/projects.test.ts:1065` | overdueTasksCountExceptDailiesCount timezone correctness › does not count a task scheduled for today as overdue in a timezone behind UTC | `crates/domain/tests/projects.rs::a_task_planned_for_today_is_not_overdue` | ported | adapt: dates are calendar dates, so no zone shifts today into overdue |
| `apps/slices/src/space/richTextItems.test.ts:21` | syncItemRichText › derives text from a written doc |  | skip | cut: Yjs rich text |
| `apps/slices/src/space/richTextItems.test.ts:29` | syncItemRichText › turns a text write into an edit that merges with an editor's seed |  | skip | cut: Yjs rich text |
| `apps/slices/src/space/richTextItems.test.ts:52` | syncItemRichText › merges a written doc with edits only the stored doc has |  | skip | cut: Yjs rich text |
| `apps/slices/src/space/richTextItems.test.ts:71` | syncItemRichText › omits cleared content |  | skip | cut: Yjs rich text |
| `apps/slices/src/space/richTextItems.test.ts:82` | syncChecklistItemRichText › keeps checklist content inline, like a title |  | skip | cut: Yjs rich text |
| `apps/slices/src/space/search.test.ts:202` | search tokens › tokenizes %j | `crates/domain/tests/search_fork.rs` | ported | verbatim table |
| `apps/slices/src/space/search.test.ts:220` | search tokens › counts repeated tokens | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:227` | search tokens › splits query runs of unsegmented scripts into pairs and phrases | `crates/domain/src/search/tokenize.rs` (unit) | ported | the parser is private |
| `apps/slices/src/space/search.test.ts:245` | search index › indexes a stale tab's rename to %s from storage |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/slices/src/space/search.test.ts:280` | search index › adds and renames tasks without reading storage in the action |  | skip | HyperDB internals |
| `apps/slices/src/space/search.test.ts:308` | search index › keeps an item queued when it changes during a drain |  | skip | HyperDB internals |
| `apps/slices/src/space/search.test.ts:338` | search index › keeps another tab's newer entry when a drain dequeues |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/slices/src/space/search.test.ts:362` | search index › queues merges from other tabs too |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/slices/src/space/search.test.ts:384` | search index › follows task edits, conversions, trash and restore | `crates/domain/tests/search_fork.rs` | ported | adapt: notes cut, so the conversion is task → template (the task is deleted) |
| `apps/slices/src/space/search.test.ts:405` | search index › indexes topic nodes only |  | skip | cut: mindmaps |
| `apps/slices/src/space/search.test.ts:445` | search index › keeps counts, lengths and totals equal to a rebuild | `crates/domain/tests/search_fork.rs` | ported | adapt: notes and mindmaps cut; also randomized in `crates/domain/tests/search_index.rs` |
| `apps/slices/src/space/search.test.ts:475` | search index › builds the index once after migration %s |  | skip | fork-internal storage migration |
| `apps/slices/src/space/search.test.ts:505` | search index › keeps totals exact when a change is indexed twice | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:524` | searchSpace › requires every word as a prefix and ranks title matches first | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:533` | searchSpace › ranks %s | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:554` | searchSpace › ranks todo tasks before done ones, then newest first | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:566` | searchSpace › finds substrings of CJK text but not pairs found apart | `crates/domain/tests/search_fork.rs` | ported |  |
| `apps/slices/src/space/search.test.ts:575` | searchSpace › searches %s text | `crates/domain/tests/search_fork.rs` | ported | Korean open-syllable cases included (no `search-1` deviation) |
| `apps/slices/src/space/search.test.ts:608` | searchHighlights › marks %j for %j | `crates/domain/tests/search_fork.rs` | ported | `search::highlights` |
| `apps/slices/src/space/selection.test.ts:134` | appHandleDropMany › keeps drops in order on %s %s %s | `crates/domain/tests/selection.rs::keeps_drops_in_order_in_sections` | ported |  |
| `apps/slices/src/space/selection.test.ts:149` | appHandleDropMany › keeps drops in order on %s %s %s | `crates/domain/tests/selection.rs::keeps_drops_in_order_in_days` | ported |  |
| `apps/slices/src/space/selection.test.ts:163` | appHandleDropMany › skips drops onto themselves and keeps the rest | `crates/domain/tests/selection.rs::skips_drops_onto_themselves_and_keeps_the_rest` | ported |  |
| `apps/slices/src/space/selection.test.ts:179` | selection actions › sets the state once per task when a task and its entry are both selected | `core` | port (proposed) | adapt: selection holds tasks, not entries |
| `apps/slices/src/space/selection.test.ts:202` | selection actions › moves entries' tasks to a project in order and keeps them scheduled | `crates/domain/tests/selection.rs::moves_entries_tasks_to_a_project_in_order_and_keeps_them_scheduled` | ported | adapt: `move_to_project` takes the items behind the rows |
| `apps/slices/src/space/selection.test.ts:228` | pasteListItemCopies › pastes copies in order after the target and keeps the originals | `crates/domain/tests/selection.rs::pastes_copies_in_order_after_the_target_and_keeps_the_originals` | ported | `drop::paste_copies` |
| `apps/slices/src/space/selection.test.ts:252` | pasteListItemCopies › records whoever pastes as the creator of the copies | `crates/domain/tests/selection.rs::records_whoever_pastes_as_the_creator_of_the_copies` | ported |  |
| `apps/slices/src/space/selection.test.ts:273` | pasteListItemCopies › schedules copies pasted into a daily list next to their originals | `crates/domain/tests/selection.rs::schedules_copies_pasted_into_a_day_next_to_their_originals` | ported |  |
| `apps/slices/src/space/selection.test.ts:289` | pasteListItemCopies › leaves nothing behind when the target rejects the copies | `crates/domain/tests/selection.rs::leaves_nothing_behind_when_the_target_rejects_the_copies` | ported |  |
| `apps/slices/src/space/selection.test.ts:308` | pasteListItemCopies › pastes copies of done tasks as todo | `crates/domain/tests/selection.rs::pastes_copies_of_done_tasks_as_todo` | ported |  |
| `apps/slices/src/space/spaceStorageMigrations.test.ts:31` | space storage migrations › loads each physical table once and applies every migration |  | skip | fork-internal storage migration |
| `apps/slices/src/space/stashEntries.test.ts:198` | stash task selectors › batch joins entries with tasks and applies state-specific ordering | `crates/domain/tests/ordering.rs::the_stash_orders_todo_by_key_and_done_by_toggle_time_then_id` | ported | adapt: no orphan entries (a stash position is a register of its task) |
| `apps/slices/src/space/stashEntries.test.ts:239` | stash task selectors › rejects changing an entry taskId |  | skip | no DailyList/entry rows in IWillDo (day/stash are task registers, PLAN §3) |
| `apps/slices/src/space/tables.test.ts:12` | storage identities › uses snake-case table names and camel-case model discriminators |  | skip | HyperDB internals |
| `apps/slices/src/space/taskTemplates.test.ts:134` | taskTemplates timezone consistency › generates one task when the spring clock change maps two occurrences to one instant | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (rec-4): HOURLY is rejected, so a rejection test |
| `apps/slices/src/space/taskTemplates.test.ts:168` | taskTemplates timezone consistency › generates tasks with the SAME IDs regardless of timezone | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:211` | taskTemplates timezone consistency › generates deterministic IDs despite 10-second clock drift between devices | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:253` | taskTemplates timezone consistency › generates deterministic IDs despite 10-second clock drift with MINUTELY rule | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (rec-4): MINUTELY is rejected, so a rejection test |
| `apps/slices/src/space/taskTemplates.test.ts:302` | taskTemplates timezone consistency › caps generation window to 2 weeks for a 10-minute rule after 1 year offline | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (rec-4): the 10-minute rule is rejected; the 2-week cap is checked with a daily rule |
| `apps/slices/src/space/taskTemplates.test.ts:338` | taskTemplates timezone consistency › generates daily tasks at day start (midnight local), not at template creation time | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:376` | taskTemplates timezone consistency › daily task at midnight is generated when local time passes midnight | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:416` | taskTemplates timezone consistency › daily task for next day is NOT generated before local midnight | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:451` | taskTemplates timezone consistency › finds daily tasks in a real-time range that crosses local midnight | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (plan-2): the instant range becomes the local dates whose midnight it holds |
| `apps/slices/src/space/taskTemplates.test.ts:483` | taskTemplates timezone consistency › generates tasks with the SAME IDs for MINUTELY rule across timezones | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (rec-4): MINUTELY is rejected, so a rejection test |
| `apps/slices/src/space/taskTemplates.test.ts:522` | taskTemplates timezone consistency › rejects reusing the source ID when converting between a task and a template | `crates/domain/tests/recurrence_templates.rs::rejects_reusing_the_source_id_when_converting` | ported | guard added to `ops::convert_to_template`/`convert_to_task` by the orchestrator |
| `apps/slices/src/space/taskTemplates.test.ts:569` | taskTemplates timezone consistency › immediately generates today's task when converting a task to a template | `crates/domain/tests/recurrence_templates.rs` | ported | through `ops::convert_to_template`, then `recurrence::generate_template` (the caller generates after converting) |
| `apps/slices/src/space/taskTemplates.test.ts:640` | taskTemplates timezone consistency › keeps the checkpoint while nothing is due | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:675` | taskTemplates timezone consistency › advances the checkpoint whenever it generates a task | `crates/domain/tests/recurrence_templates.rs` | ported |  |
| `apps/slices/src/space/taskTemplates.test.ts:707` | taskTemplates timezone consistency › generates only the requested template | `crates/domain/tests/recurrence_templates.rs` | ported | via `recurrence::generate_template` |
| `apps/slices/src/space/taskTime.test.ts:121` | task time and duration › gives generated tasks the template time and duration |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:141` | task time and duration › reads dated entries with their tasks for the requested dates only | `domain` | port (proposed) | agenda query by dates; adapt: drop time |
| `apps/slices/src/space/taskTime.test.ts:165` | task time and duration › projects upcoming template occurrences exactly as generation creates them | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (plan-2): no template time |
| `apps/slices/src/space/taskTime.test.ts:215` | task time and duration › puts late-evening sub-daily occurrences on their local day | `crates/domain/tests/recurrence_templates.rs` | ported | adapt (rec-4): HOURLY is rejected, so a rejection test |
| `apps/slices/src/space/taskTime.test.ts:263` | task time and duration › ignores the template time for sub-daily rules |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:287` | task time and duration › keeps the time across reschedules and drops it when unscheduled |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:344` | task time and duration › carries time and duration over when a task becomes a template |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:380` | task time and duration › rejects malformed times and durations |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:409` | task time and duration › round-trips time and duration through backups |  | skip | cut: times/durations |
| `apps/slices/src/space/taskTime.test.ts:460` | task time and duration › drops malformed time and duration values from restored backups |  | skip | cut: times/durations |
| `apps/slices/src/space/trash.test.ts:170` | trash › trashing removes the task and restoring brings back its rows | `crates/domain/tests/trash.rs::trashing_hides_the_task_and_restoring_brings_it_back` | ported | adapt: `trashed_at` register (rows kept, hidden from views) instead of a snapshot |
| `apps/slices/src/space/trash.test.ts:209` | trash › deleting a note trashes it and restoring brings it back |  | skip | cut: notes |
| `apps/slices/src/space/trash.test.ts:226` | trash › restores a note into the inbox when its section is gone |  | skip | cut: notes |
| `apps/slices/src/space/trash.test.ts:240` | trash › backups keep trashed notes restorable |  | skip | cut: notes |
| `apps/slices/src/space/trash.test.ts:253` | trash › backups keep trashed tasks restorable |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/trash.test.ts:266` | trash › backups move trashed entries onto the target space's DailyList |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/slices/src/space/trash.test.ts:316` | trash › restores into the inbox when the task's section is gone | `crates/domain/tests/trash.rs::restores_into_the_inbox_when_the_section_is_gone` | ported |  |
| `apps/slices/src/space/trash.test.ts:333` | trash › purges only rows trashed more than 30 days ago | `crates/domain/tests/trash.rs::purges_only_tasks_trashed_more_than_30_days_ago` | ported | domain `ops::purge_expired` (tombstones); the server's 30-day job (M2 B2) calls it |
| `apps/slices/src/space/utils.test.ts:19` | getDMY / parseDMY › round-trips a local date through getDMY and parseDMY across timezones | `crates/domain/tests/ordering.rs::plan_dates_are_calendar_dates` | ported | adapt: `LocalDate` calendar dates (no zone) |
| `apps/slices/src/space/utils.test.ts:40` | getDMY / parseDMY › parses a yyyy-MM-dd string to local midnight of that calendar day | `crates/domain/tests/ordering.rs::plan_dates_are_calendar_dates` | ported | adapt: `LocalDate` calendar dates (no zone) |
| `apps/slices/src/space/utils.test.ts:50` | getDMY / parseDMY › regression: differs from the naive `new Date(dmyString)` conversion in timezones behind UTC | `crates/domain/tests/ordering.rs::plan_dates_are_calendar_dates` | ported | adapt: `LocalDate` calendar dates (no zone) |
| `apps/api/src/analytics.test.ts:10` | backend analytics › stays disabled when the PostHog key is absent or blank |  | skip | cut: telemetry |
| `apps/api/src/analytics.test.ts:24` | backend analytics › captures typed events and shuts down once |  | skip | cut: telemetry |
| `apps/api/src/analytics.test.ts:74` | backend analytics › derives successful public API product events |  | skip | cut: telemetry |
| `apps/api/src/appRouter.analytics.test.ts:9` | app router analytics › captures successful signup, login, and API token creation |  | skip | cut: telemetry |
| `apps/api/src/attachments/cleanup.test.ts:388` | attachment storage cleanup › removes bytes a grace period after this server saw them unused |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:401` | attachment storage cleanup › deletes files no item listed for the grace period |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:418` | attachment storage cleanup › keeps bytes whose row arrived while the sweep ran |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:438` | attachment storage cleanup › unlists files from deleted topics and comments, not from ones yet to arrive |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:456` | attachment storage cleanup › keeps files used as backgrounds |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:467` | attachment storage cleanup › unlists backgrounds of deleted projects and mindmaps |  | skip | cut: attachments |
| `apps/api/src/attachments/cleanup.test.ts:480` | attachment storage cleanup › an expired file listed again is not deleted |  | skip | cut: attachments |
| `apps/api/src/attachments/storage.test.ts:42` | local attachment storage › writes a streamed body and returns its checksum |  | skip | cut: attachments |
| `apps/api/src/attachments/storage.test.ts:55` | local attachment storage › leaves nothing behind for %s content |  | skip | cut: attachments |
| `apps/api/src/attachments/storage.test.ts:76` | local attachment storage › listing removes temp files a crash left behind |  | skip | cut: attachments |
| `apps/api/src/attachments/storage.test.ts:96` | S3 attachment storage › reports bytes S3 rejects by checksum as mismatched content |  | skip | cut: attachments |
| `apps/api/src/backup/BackupScheduler.test.ts:88` | BackupScheduler › getDueTiers logic › triggers backup when no tier states exist |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:105` | BackupScheduler › getDueTiers logic › triggers backup when scheduled time has changed |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:169` | BackupScheduler › getDueTiers logic › does not trigger backup when all tiers are current |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:246` | BackupScheduler › getDueTiers logic › skips tier with backup in progress |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:273` | BackupScheduler › start and stop › start sets up interval |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:285` | BackupScheduler › start and stop › stop clears interval |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:297` | BackupScheduler › start and stop › calls checkAndRunBackups on start |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:313` | BackupScheduler › start and stop › does not overlap backup checks |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:331` | BackupScheduler › start and stop › waits for an active backup check before stopping |  | skip | cut: S3 backups |
| `apps/api/src/backup/BackupScheduler.test.ts:354` | BackupScheduler › error handling › continues after backup failure |  | skip | cut: S3 backups |
| `apps/api/src/backup/RetentionPolicy.test.ts:23` | RetentionPolicy › getRetentionCount › returns correct counts for each tier |  | skip | cut: S3 backups |
| `apps/api/src/backup/RetentionPolicy.test.ts:34` | RetentionPolicy › getCutoffDate › hourly: calculates cutoff based on interval * count |  | skip | cut: S3 backups |
| `apps/api/src/backup/RetentionPolicy.test.ts:53` | RetentionPolicy › getCutoffDate › daily: calculates cutoff for configured days |  | skip | cut: S3 backups |
| `apps/api/src/backup/RetentionPolicy.test.ts:71` | RetentionPolicy › getCutoffDate › weekly: calculates cutoff for configured weeks |  | skip | cut: S3 backups |
| `apps/api/src/backup/RetentionPolicy.test.ts:89` | RetentionPolicy › getCutoffDate › monthly: calculates cutoff for configured months |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:23` | ScheduledTimeCalculator › getScheduledTime › hourly: rounds down to nearest 4-hour boundary |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:47` | ScheduledTimeCalculator › getScheduledTime › daily: returns start of current day |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:59` | ScheduledTimeCalculator › getScheduledTime › weekly: returns start of current week (Monday) |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:70` | ScheduledTimeCalculator › getScheduledTime › monthly: returns start of current month |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:81` | ScheduledTimeCalculator › getScheduledTime › throws error for unknown tier |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:91` | ScheduledTimeCalculator › getNextScheduledTime › hourly: adds interval hours |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:100` | ScheduledTimeCalculator › getNextScheduledTime › daily: adds one day |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:109` | ScheduledTimeCalculator › getNextScheduledTime › weekly: adds one week |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:119` | ScheduledTimeCalculator › getNextScheduledTime › monthly: adds one month |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:130` | ScheduledTimeCalculator › getDueTiers › returns all tiers when none have run before |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:146` | ScheduledTimeCalculator › getDueTiers › returns only hourly when last scheduled time is different |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:207` | ScheduledTimeCalculator › getDueTiers › returns multiple tiers when multiple windows have changed |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:268` | ScheduledTimeCalculator › getDueTiers › skips tiers with backup in progress |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:296` | ScheduledTimeCalculator › getDueTiers › returns empty array when all tiers are up to date |  | skip | cut: S3 backups |
| `apps/api/src/backup/ScheduledTimeCalculator.test.ts:356` | ScheduledTimeCalculator › getDueTiers › respects WBD_BACKUP_ENABLED_TIERS configuration |  | skip | cut: S3 backups |
| `apps/api/src/calendars/calendars.test.ts:445` | CalDAV sources › discovers event calendars and mirrors them incrementally |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:524` | CalDAV sources › reconnecting an account keeps its source, event ids and unticked calendars |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:564` | CalDAV sources › follows changes through sync-collection |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:640` | CalDAV sources › keeps both of two calendar toggles made at once |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:661` | CalDAV sources › a sync queued while removing a source writes nothing |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:688` | CalDAV sources › a source whose space was deleted removes itself on its next sync |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:707` | CalDAV sources › rejects wrong credentials before saving the source |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:722` | CalDAV sources › records a failing source and retries it on the next interval |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:745` | CalDAV sources › refreshing a space syncs the user's sources and reports failures |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:793` | CalDAV source safety › does not send the password to a host found during discovery |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:812` | CalDAV source safety › re-ticking a calendar unticked during a failed sync restores its events |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:842` | CalDAV source safety › hides an unticked calendar even when the server fails |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:877` | CalDAV source safety › splits a multiget answered too large and drops only an oversized event |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:908` | CalDAV source safety › drops an event whose update can no longer be stored |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:934` | ICS sources › stores one row per event UID with its timezone |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:999` | ICS sources › skips a feed the server reports unchanged |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1029` | ICS sources › rejects an address that is not a calendar |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1058` | sync window › mirrors only as far back as the source's window |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1105` | sync window › drops an aged-out event from a feed the server reports unchanged |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1129` | sync window › re-reads an unchanged feed when the window widens |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1153` | syncDueCalendarSources › syncs due sources of loaded spaces only |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1191` | syncDueCalendarSources › a slow source does not hold up the others |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1225` | guarded calendar HTTP › %s private: %s |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1266` | guarded calendar HTTP › refuses private hosts unless allowed |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1283` | guarded calendar HTTP › caps the response size |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1289` | guarded calendar HTTP › fails a response cut off mid-body without waiting for the timeout |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1309` | guarded calendar HTTP › drops credentials when redirected to another site |  | skip | cut: calendars |
| `apps/api/src/calendars/calendars.test.ts:1319` | guarded calendar HTTP › credentials from %s to %s: %s |  | skip | cut: calendars |
| `apps/api/src/captcha/verifyCaptchaToken.test.ts:11` | CAPTCHA verification › passes an abort signal to Cloudflare and preserves a timely response |  | skip | cut: password/email auth (captcha) |
| `apps/api/src/captcha/verifyCaptchaToken.test.ts:22` | CAPTCHA verification › treats an aborted verification as a failed CAPTCHA |  | skip | cut: password/email auth (captcha) |
| `apps/api/src/captcha/verifyCaptchaToken.test.ts:35` | CAPTCHA verification › rethrows a non-abort fetch failure |  | skip | cut: password/email auth (captcha) |
| `apps/api/src/dailyBackground/dailyBackground.test.ts:32` | daily background › fetches when missing or a day old, and keeps a fresh photo |  | skip | cut: backgrounds/photo of the day |
| `apps/api/src/dailyBackground/dailyBackground.test.ts:58` | daily background › a failed fetch keeps the old photo |  | skip | cut: backgrounds/photo of the day |
| `apps/api/src/dailyBackground/dailyBackground.test.ts:80` | daily background › the query hides a stored photo once the key is removed |  | skip | cut: backgrounds/photo of the day |
| `apps/api/src/db/db.test.ts:62` | server database startup › does not record skip-sync clock migration writes in the server feed |  | skip | fork-internal storage migration |
| `apps/api/src/db/db.test.ts:105` | server sync table order › lists every %s syncable table so uploads are committed |  | reference | informs server: every synced entity table is part of the sync schema |
| `apps/api/src/db/turso.test.ts:45` | Turso database names › uses a stable main database name |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:51` | Turso database names › keeps the complete UUID visible in user and space database names |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:60` | Turso database names › rejects a prefix that is too long for a user database name |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:68` | Turso database names › accepts the longest possible prefix for a space database name |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:75` | Turso database names › rejects a prefix that is too long for a space database name |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:83` | Turso database names › rejects a non-UUID user or space database ID |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:89` | Turso database names › rejects a prefix that is too long for the main database name |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:99` | Turso Cloud database credentials › creates a database token without requesting attach permissions |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:125` | Turso Cloud database credentials › refreshes with a token scoped to the same database |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:172` | Turso Cloud database credentials › replaces an idle session before the next SQL job when probing fails |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:212` | Turso Cloud database credentials › retries replacement after an idle-probe replacement fails |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:261` | Turso Cloud database credentials › does not block SQL while a replaced connection is closing |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:294` | Turso Cloud database credentials › does not replace a connection in the middle of a transaction |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:325` | Turso Cloud database credentials › replaces an expired connection without replaying the failed query |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:369` | Turso Cloud database credentials › replaces a connection after a pipeline 404 without replaying |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:409` | Turso Cloud database credentials › does not replace a connection after an HTTP 429 response |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:445` | Turso Cloud database credentials › does not classify SQL before recovering an expired connection |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:481` | Turso Cloud database credentials › executes a prepared statement on the current rotated connection |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:519` | Turso Cloud database credentials › serializes jobs and rotates the connection between jobs |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:573` | Turso Cloud database credentials › close rejects new jobs and drains jobs already in the queue |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:623` | Turso Cloud database credentials › retries after a driver-enforced readiness probe timeout |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:665` | Turso Cloud database credentials › fails fast when a replacement endpoint returns 404 |  | skip | cut: Turso/tursod |
| `apps/api/src/db/turso.test.ts:696` | Turso Cloud database credentials › replaces an expired transaction connection without retrying the statement |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:66` | TursodSqlExecutor › uses exec for connection initialization and tagged SQL |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:115` | TursodSqlExecutor › decodes every SQLite value returned by a prepared statement |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:144` | TursodSqlExecutor › preserves structured handler errors |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:180` | TursodSqlExecutor › does not retry a failed statement |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:218` | TursodSqlExecutor › drains queued jobs and rejects work queued after close |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:253` | TursodSqlExecutor › times out a stalled request and continues queued work |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:308` | TursodSqlExecutor › times out a stalled ${description} response body and settles close |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:342` | TursodSqlExecutor › treats an ambiguous cleanup rollback as complete on a fresh connection |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:374` | TursodSqlExecutor › rotates after a server restart transaction-state mismatch |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:449` | TursodSqlExecutor › handles savepoint cleanup without allowing writes after a server rollback |  | skip | cut: Turso/tursod |
| `apps/api/src/db/tursod.test.ts:502` | TursodSqlExecutor › releases the HyperDB transaction lock after tursod already rolled back a failed query |  | skip | cut: Turso/tursod |
| `apps/api/src/e2e/attachments.test.ts:30` | covers every attachment operation |  | skip | cut: attachments |
| `apps/api/src/e2e/attachments.test.ts:222` | inline references list the file under the item |  | skip | cut: attachments |
| `apps/api/src/e2e/attachments.test.ts:260` | a mindmap topic lists files and shows a cover |  | skip | cut: attachments |
| `apps/api/src/e2e/attachments.test.ts:337` | rejects unauthenticated uploads before reading their body |  | skip | cut: attachments |
| `apps/api/src/e2e/attachments.test.ts:350` | rejects uploads over 50 MB with a documented error |  | skip | cut: attachments |
| `apps/api/src/e2e/attachments.test.ts:366` | streams uploads larger than the default body limit |  | skip | cut: attachments |
| `apps/api/src/e2e/checklistItems.test.ts:20` | covers every checklist-item operation for tasks and templates |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/comments.test.ts:21` | covers every comment operation |  | skip | cut: comments |
| `apps/api/src/e2e/comments.test.ts:94` | rejects empty comments and items that take none |  | skip | cut: comments |
| `apps/api/src/e2e/comments.test.ts:168` | replies join one thread and go with their comment |  | skip | cut: comments |
| `apps/api/src/e2e/comments.test.ts:218` | a comment's files are used by its item, not listed on it |  | skip | cut: comments |
| `apps/api/src/e2e/dailyLists.test.ts:15` | covers every daily-list operation | `crates/server/src/rest/tests.rs::schedules_positions_and_reschedules_a_task` | ported | adapt: only `GET …/daily-lists/{date}/items`; no time |
| `apps/api/src/e2e/databaseConcurrency.test.ts:21` | queues concurrent writes to the same user database |  | skip | fork per-user databases; IWillDo keeps membership in the server store |
| `apps/api/src/e2e/databaseConcurrency.test.ts:53` | queues concurrent writes to the same space database | `server` | port (proposed) | concurrent writes to one space serialize |
| `apps/api/src/e2e/mcp.test.ts:65` | answers plain JSON-RPC requests and takes only an assistant's token | `crates/server/src/mcp/tests.rs::answers_plain_json_rpc_and_takes_a_token` | ported | adapt: a user's own bearer is accepted too (proposed mcp-6); transport edges in `transport_rules_match_the_sdk` |
| `apps/api/src/e2e/mcp.test.ts:104` | plans a day through bulk tools and reads it back | `crates/server/src/mcp/tests.rs::plans_a_day_through_bulk_tools_and_reads_it_back` | ported | adapt: `time` accepted and ignored (plan-2); state read from the space instead of REST v1 getTask |
| `apps/api/src/e2e/mcp.test.ts:253` | a failing batch entry applies nothing | `crates/server/src/mcp/tests.rs::a_failing_batch_entry_applies_nothing` | ported |  |
| `apps/api/src/e2e/mcp.test.ts:278` | creates a project with its sections and tasks | `crates/server/src/mcp/tests.rs::creates_a_project_with_its_sections_and_tasks` | ported |  |
| `apps/api/src/e2e/mcp.test.ts:297` | asks for spaceId when the account has several spaces | `crates/server/src/mcp/tests.rs::asks_for_space_id_when_the_account_has_several_spaces` | ported |  |
| `apps/api/src/e2e/mcp.test.ts:313` | viewers read but can't write, and see who made what | `crates/server/src/mcp/tests.rs::members_see_who_made_what` | ported | adapt: viewer role cut (roles-1); the creator attribution half kept |
| `apps/api/src/e2e/mcp.test.ts:346` | assigns tasks to members by email and names the assignee | `crates/server/src/mcp/tests.rs::assigns_tasks_to_members_by_email_and_names_the_assignee` | ported |  |
| `apps/api/src/e2e/mcp.test.ts:396` | organizes projects into folders and deletes into the trash | `crates/server/src/mcp/tests.rs::organizes_projects_into_folders_and_deletes_into_the_trash` | ported | adapt: the nested `time needs a date` error became a bad parent (times cut, plan-2); the template made through the domain (REST template routes are outside the subset) |
| `apps/api/src/e2e/mcp.test.ts:520` | comments on items, replies, edits and deletes in batches |  | skip | cut: comments |
| `apps/api/src/e2e/mindmaps.test.ts:25` | covers every mindmap operation |  | skip | cut: mindmaps |
| `apps/api/src/e2e/mindmaps.test.ts:328` | a mindmap's background is set on create and update |  | skip | cut: mindmaps |
| `apps/api/src/e2e/notes.test.ts:21` | covers every note operation and both conversions |  | skip | cut: notes |
| `apps/api/src/e2e/notes.test.ts:121` | drops a converted task's schedule and rejects scheduling a note |  | skip | cut: notes |
| `apps/api/src/e2e/persistence.test.ts:21` | persists generated-client mutations in the real database across restart |  | reference | server state survives a restart (exercised through the full v1 client) |
| `apps/api/src/e2e/projectFolders.test.ts:21` | covers every project folder operation and nests projects |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/projectSections.test.ts:20` | covers every project-section operation |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/projects.test.ts:18` | covers every project operation |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/search.test.ts:17` | searches tasks, notes and mindmap topics |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/sharing.test.ts:58` | a viewer is refused every write to a space |  | skip | cut: viewer role |
| `apps/api/src/e2e/sharing.test.ts:84` | a viewer of a shared space reads it but can't change it |  | skip | cut: viewer role |
| `apps/api/src/e2e/sharing.test.ts:175` | a public link lets anyone read that space, without emails |  | skip | cut: public links |
| `apps/api/src/e2e/spaces.test.ts:13` | covers every space operation and authentication boundaries | `crates/server/src/rest/tests.rs::lists_spaces_and_guards_every_route` | ported | adapt: only `GET /api/v1/spaces`, roles owner/member (roles-1); the auth boundaries of every kept route |
| `apps/api/src/e2e/stash.test.ts:17` | covers every stash operation |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/taskTemplates.test.ts:22` | covers every task-template operation and both conversions |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/e2e/taskTemplates.test.ts:157` | passes template time and duration to generated tasks |  | skip | cut: times/durations |
| `apps/api/src/e2e/tasks.test.ts:27` | covers every task operation, including pagination and scheduling | `crates/server/src/rest/tests.rs::moves_tasks_using_id_based_placement_and_rejects_outside_anchors`, `crates/server/src/rest/tests.rs::schedules_positions_and_reschedules_a_task` | ported | adapt: the `move`/`schedule`/section-items parts; no time |
| `apps/api/src/e2e/tasks.test.ts:185` | stores a schedule time and a duration estimate on tasks |  | skip | cut: times/durations |
| `apps/api/src/e2e/tasks.test.ts:307` | assigns tasks and templates, and gives scheduled tasks the project's owner |  | reference | assignee REST ops are outside the subset; behaviour ported via assignees.test.ts and mcp.test.ts |
| `apps/api/src/email/email.test.ts:145` | account email (${engine}) › email change links expire, are replaced on resend, and are cancelled by password recovery |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:211` | account email (${engine}) › unconfirmed email changes require the password and invalidate old mailbox links |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:262` | account email (${engine}) › confirmed changes require a single-use approval from the current mailbox, then verify the new one |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:319` | account email (${engine}) › email changes reject occupied addresses and recheck availability on confirmation |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:358` | account email (${engine}) › email changes work without email delivery only for unconfirmed accounts |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:388` | account email (${engine}) › email change rechecks passwords and session revocation inside the transaction |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:421` | account email (${engine}) › signup grants access, verification is single-use, and welcome is sent once |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:464` | account email (${engine}) › resends invalidate old links and pending payloads; cooldown and hourly limits persist |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:532` | account email (${engine}) › reset verifies ownership, revokes tokens, cancels links and enqueues both notifications |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:588` | account email (${engine}) › invalid reset links skip hashing through the service and HTTP endpoint |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:665` | account email (${engine}) › reset rechecks the challenge if it is consumed while hashing |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:711` | account email (${engine}) › expired and wrong-purpose links cannot mutate credentials |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:760` | durable delivery › outbox and leases survive database reopen; competing claims cannot send twice |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:816` | durable delivery › stop waits for the active drain and resolves even if it fails |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:861` | durable delivery › retry keeps identical payload and idempotency key when the provider accepted before disconnect |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:892` | durable delivery › permanent failures, expiry, cleanup, and superseded claims remove payloads |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:927` | configuration and templates › email is optional, partial or unsafe configuration fails |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:955` | configuration and templates › all templates have text, HTML, trusted fragment links, and no password |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:987` | real Fastify account endpoints › email changes reject an authenticated context without a token |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1005` | real Fastify account endpoints › email changes authenticate the account, validate input and require a password before confirmation |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1063` | real Fastify account endpoints › default limits allow shared-IP recovery flows and separate sending from consumption |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1169` | real Fastify account endpoints › signup, verification, reset and login work against a real database and HTTP server |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1257` | real Fastify account endpoints › established WebSocket connections cannot mint tokens after reset |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1294` | real Fastify account endpoints › email-disabled installs retain signup and login; sending is rate limited |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1352` | feedback › emails the configured address with the sender as reply-to |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1412` | Resend SDK integration › uses the SDK with idempotency keys and classifies provider failures |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1461` | revoked sessions cannot receive further subscription notifications |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1500` | token creation authenticated before a reset cannot issue a new token after it |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1537` | email workers on separate database connections › competing workers deliver one job once and recover from SQLite contention |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/email/email.test.ts:1565` | email workers on separate database connections › a replacement worker reclaims a stalled sender with the same provider idempotency key |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/env.test.ts:5` | environment config › applies defaults for unset variables |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/env.test.ts:29` | environment config › coerces numbers and booleans, trims tokens, and keeps an explicit DB path |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/env.test.ts:50` | environment config › rejects %s |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/env.test.ts:63` | environment config › requires the variables an enabled backend needs |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/env.test.ts:91` | environment config › does not need Redis for a rate-limit backend that is disabled |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/google/google.test.ts:203` | Google accounts › signup is passwordless; stable subject wins over changed email and cannot be replayed |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:242` | Google accounts › same email rejects Google signin, including case differences, without issuing a token |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:267` | Google accounts › an OIDC server names its provider in auth config, errors, and analytics |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:296` | Google accounts › linking requires the original session and current password, and preserves app email |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:329` | Google accounts › revocation during linking prevents completion; disconnect needs verified email |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:343` | Google accounts › non-authoritative email stays unverified; password reset establishes a password |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:388` | Google accounts › wrong proof, expired, cancelled, and denied flows never authenticate |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:409` | Google accounts › concurrent completion issues exactly one credential |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:421` | Google accounts › competing links give a Google identity exactly one owner |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:440` | Google accounts › disabling Google still allows an authenticated user to disconnect |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:458` | Google accounts › upgrades a persisted users table created before Google support |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:502` | Google accounts › legacy email backfill preserves case-only duplicate accounts |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:535` | Google accounts › password login and recovery prefer exact legacy emails before normalized lookup |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:598` | Google accounts › desktop flows finish only with the code returned to the loopback listener |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:653` | Google accounts › HTTP launch binds the browser; tRPC completes through the real server |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:726` | Google accounts › ${desktop ? "desktop" : "browser"} ${intent} returns to the app after ${outcome} |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:800` | Google accounts › pending and ready flows survive a database reopen |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:838` | Google accounts › flows created before origin tracking retain the configured origin |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:878` | Google accounts › ${origin} keeps ${desktop ? "desktop" : "browser"} ${link ? "linking" : "signin"} on its starting origin |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:964` | Google accounts › unrecognized origins cannot start flows or override the configured origin through proxy headers |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:1012` | origin selection allows only the configured deployment or the two hosted domains |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:1038` | Google configuration is optional, complete, and restricts public URLs |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/google.test.ts:1064` | OIDC configuration is complete, exclusive with Google, and keeps the issuer exact |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/oidcProvider.test.ts:95` | authorization requests use discovery, PKCE, the nonce, and the configured callback |  | skip | fork server-side Google/OIDC flow; IWillDo uses public PKCE clients + JWKS (PLAN §4) |
| `apps/api/src/google/oidcProvider.test.ts:113` | verify exchanges the code with client credentials and the PKCE verifier |  | skip | fork server-side Google/OIDC flow; IWillDo uses public PKCE clients + JWKS (PLAN §4) |
| `apps/api/src/google/oidcProvider.test.ts:135` | verify rejects a token for another audience, issuer, nonce, or signer, and unverified email |  | skip | fork server-side Google/OIDC flow; IWillDo uses public PKCE clients + JWKS (PLAN §4) |
| `apps/api/src/google/oidcProvider.test.ts:150` | discovery is lazy, checks the issuer, and retries after a failure |  | skip | fork server-side Google/OIDC flow; IWillDo uses public PKCE clients + JWKS (PLAN §4) |
| `apps/api/src/google/privacy.test.ts:8` | Google credentials are removed from URLs and separately collected query/cookie fields |  | skip | cut: telemetry |
| `apps/api/src/google/privacy.test.ts:29` | auth trace and child span attributes redact absolute and relative requests |  | skip | cut: telemetry |
| `apps/api/src/google/privacy.test.ts:75` | root trace query is scrubbed when only the transaction request has the path |  | skip | cut: telemetry |
| `apps/api/src/google/provider.test.ts:91` | provider requests minimal scopes, PKCE, nonce, and the configured callback |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:104` | valid signed Google claims produce a stable identity |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:112` | authorization and concurrent token exchanges keep each flow's registered origin |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:150` | rejects ${label} |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:154` | rejects a corrupted signature |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:157` | rejects a malformed JWT |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:160` | third-party email requires app verification |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/google/provider.test.ts:170` | verified Workspace email is authoritative |  | skip | cut: Google sign-in / password accounts |
| `apps/api/src/http/v1.test.ts:147` | v1 recurring-task preparation › preserves the generation checkpoint while updating a recurrence | `server` | port (proposed) | server-side recurring generation before reads |
| `apps/api/src/http/v1.test.ts:187` | v1 recurring-task preparation › checks recurrence at most once per generation interval | `server` | port (proposed) | server-side recurring generation before reads |
| `apps/api/src/instrument.test.ts:12` | Sentry configuration › is disabled without a WBD_SENTRY_DSN |  | skip | cut: telemetry |
| `apps/api/src/instrument.test.ts:17` | Sentry configuration › uses only WBD-prefixed Sentry settings |  | skip | cut: telemetry |
| `apps/api/src/instrument.test.ts:36` | Sentry configuration › samples 10 percent of traces by default |  | skip | cut: telemetry |
| `apps/api/src/instrument.test.ts:42` | Sentry configuration › accepts zero to disable tracing |  | skip | cut: telemetry |
| `apps/api/src/instrument.test.ts:51` | Sentry configuration › rejects an invalid trace sample rate |  | skip | cut: telemetry |
| `apps/api/src/instrument.test.ts:61` | Sentry isolates authenticated users and skips expected request errors |  | skip | cut: telemetry |
| `apps/api/src/mcp/views.test.ts:43` | stash paging keeps entries that share a token across a page edge | `crates/server/src/mcp/tests.rs::stash_paging_keeps_entries_that_share_a_key` | ported |  |
| `apps/api/src/rateLimit.test.ts:46` | tRPC rate limiting › limits login per trusted client IP without limiting unrelated procedures |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/rateLimit.test.ts:93` | tRPC rate limiting › requires a URL for the Redis backend |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/rateLimit.test.ts:105` | tRPC rate limiting › can disable global and procedure-specific limits explicitly |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/rateLimit.test.ts:136` | tRPC rate limiting › limits Todoist imports per user instead of per IP |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/rateLimit.test.ts:180` | tRPC rate limiting › applies a broad per-IP limit to every Fastify route |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/rateLimit.test.ts:218` | tRPC rate limiting › public files do not consume the API budget and remain available after it is exhausted |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/server.test.ts:8` | API documentation › serves the OpenAPI document through Scalar |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/server.test.ts:170` | the public frontend route opts out of the API limit |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/serverInstance.test.ts:8` | server instance identity › prefers an explicit instance id over Fly's machine id |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/serverInstance.test.ts:17` | server instance identity › uses Fly's machine id when no override is configured |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/serverInstance.test.ts:23` | server instance identity › generates a process-local identity outside a clustered environment |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/serverInstance.test.ts:29` | server instance identity › includes the instance identity in database sync client ids |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/services/projects.test.ts:78` | listSpaceProjects › returns public project fields in display order and enforces ownership |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/projects.test.ts:149` | listSpaceProjects › registers database access for an authorized unregistered space |  | skip | fork per-user databases; IWillDo keeps membership in the server store |
| `apps/api/src/services/projects.test.ts:185` | listSpaceProjects › does not let a user claim an unknown unregistered space |  | skip | fork per-user databases; IWillDo keeps membership in the server store |
| `apps/api/src/services/sectionsTasks.test.ts:329` | section and task services › lists project sections in display order without order tokens |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:366` | section and task services › gets individual projects and sections |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:385` | section and task services › lists todo tasks and templates as items, or done tasks only | `crates/server/src/rest/tests.rs::lists_todo_tasks_and_templates_as_items_or_done_tasks_only` | ported |  |
| `apps/api/src/services/sectionsTasks.test.ts:417` | section and task services › creates and moves tasks using ID-based placement | `crates/server/src/rest/tests.rs::moves_tasks_using_id_based_placement_and_rejects_outside_anchors` | ported | adapt: creation with a placement is outside the subset; the move half |
| `apps/api/src/services/sectionsTasks.test.ts:459` | section and task services › rejects anchors outside the destination section | `crates/server/src/rest/tests.rs::moves_tasks_using_id_based_placement_and_rejects_outside_anchors` | ported | adapt: through `move` (create is outside the subset) |
| `apps/api/src/services/sectionsTasks.test.ts:473` | section and task services › updates task state and deletes the task |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:513` | section and task services › creates, updates, repositions, and deletes projects |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:556` | section and task services › creates, updates, repositions, and deletes sections |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:626` | section and task services › rejects creating, moving, or deleting inbox sections | `crates/domain/tests/projects.rs::rejects_creating_moving_or_deleting_inbox_sections` | ported | domain rules with the REST messages (create/move into the inbox, move/delete its section) |
| `apps/api/src/services/sectionsTasks.test.ts:668` | section and task services › schedules, positions, and reschedules a task | `crates/server/src/rest/tests.rs::schedules_positions_and_reschedules_a_task` | ported | adapt: no time; unscheduling is MCP's `date: null` (in the MCP tests) |
| `apps/api/src/services/sectionsTasks.test.ts:781` | section and task services › paginates tasks and lists daily-list ranges | `crates/server/src/rest/tests.rs::schedules_positions_and_reschedules_a_task` | ported | adapt: the daily-list items part (task pagination and ranges are outside the subset) |
| `apps/api/src/services/sectionsTasks.test.ts:862` | section and task services › lists overdue and upcoming tasks from the scheduled index | `crates/server/src/mcp/tests.rs::overdue_tasks_by_date_then_id_with_a_more_line` | ported | adapt: through `get_agenda`'s overdue list; upcoming = its later days |
| `apps/api/src/services/sectionsTasks.test.ts:913` | section and task services › keeps live scheduled tasks reachable across a same-date missing task | `crates/server/src/mcp/tests.rs::overdue_tasks_by_date_then_id_with_a_more_line` | ported | adapt: a trashed task on the same date instead of a missing row |
| `apps/api/src/services/sectionsTasks.test.ts:944` | section and task services › lists, adds, repositions, and removes stash tasks |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:1089` | section and task services › creates a stash task in the inbox | `crates/server/src/mcp/tests.rs::plans_a_day_through_bulk_tools_and_reads_it_back` | ported | adapt: via MCP `create_tasks` with `stash: true` (lands in the inbox) |
| `apps/api/src/services/sectionsTasks.test.ts:1119` | section and task services › creates, updates, moves, and deletes task templates |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:1187` | section and task services › converts between tasks and templates |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/sectionsTasks.test.ts:1220` | section and task services › manages and repositions checklist items for tasks and templates |  | skip | cut: REST outside the ido-api subset (PLAN §4); behaviour covered by domain/MCP rows |
| `apps/api/src/services/spaces.test.ts:32` | space service › creates, updates, lists, and deletes spaces in the user's database | `server` | port (proposed) | adapt: spaces live in the server store, not a per-user DB |
| `apps/api/src/services/syncNotifications.test.ts:15` | database sync notifications › coalesces committed syncable changes into one notification | `server` | port (proposed) | adapt: live-update hint becomes SSE `GET /api/v1/events` |
| `apps/api/src/services/syncNotifications.test.ts:43` | database sync notifications › rejects an inaccessible database before the subscription starts | `server` | port (proposed) | adapt: live-update hint becomes SSE `GET /api/v1/events` |
| `apps/api/src/services/syncNotifications.test.ts:64` | database sync notifications › delivers a notification received while the previous one is yielded | `server` | port (proposed) | adapt: live-update hint becomes SSE `GET /api/v1/events` |
| `apps/api/src/services/syncNotifications.test.ts:97` | database sync notifications › stops waiting when the subscription is cancelled | `server` | port (proposed) | adapt: live-update hint becomes SSE `GET /api/v1/events` |
| `apps/api/src/sharing/sharing.test.ts:189` | space sharing › spaces registered before sharing belong to their creator |  | reference | informs migrate: spaces registered before sharing belong to their creator |
| `apps/api/src/sharing/sharing.test.ts:195` | space sharing › an invite link adds the space to the invitee's list once | `server` | port (proposed) | adapt: invites by Authentik username; a pending invite binds at first sign-in (PLAN §4) |
| `apps/api/src/sharing/sharing.test.ts:237` | space sharing › a join that fails to update the list can be retried |  | skip | fork per-user databases; IWillDo keeps membership in the server store |
| `apps/api/src/sharing/sharing.test.ts:255` | space sharing › a half-finished join can't bring back a removed member | `server` | port (proposed) | a removed member can't rejoin through a stale join |
| `apps/api/src/sharing/sharing.test.ts:271` | space sharing › viewers read but can't write |  | skip | cut: viewer role |
| `apps/api/src/sharing/sharing.test.ts:294` | space sharing › only owners and admins manage members, and nobody demotes the owner | `server` | port (proposed) | adapt: roles are owner/member only; only the owner manages members |
| `apps/api/src/sharing/sharing.test.ts:335` | space sharing › a rename reaches every member's list; only owners and admins rename | `server` | port (proposed) | adapt: who may rename is not fixed by PLAN (fork: owner/admin) |
| `apps/api/src/sharing/sharing.test.ts:353` | space sharing › removing or leaving takes the space out of the member's list | `server` | port (proposed) |  |
| `apps/api/src/sharing/sharing.test.ts:376` | space sharing › demoting a member to viewer disconnects their calendars |  | skip | cut: calendars |
| `apps/api/src/sharing/sharing.test.ts:400` | space sharing › a removal that fails to disconnect calendars can be retried |  | skip | cut: calendars |
| `apps/api/src/sharing/sharing.test.ts:418` | space sharing › leaving never deletes a space its caller now owns | `server` | port (proposed) |  |
| `apps/api/src/sharing/sharing.test.ts:430` | space sharing › transferring ownership swaps the roles; the owner deletes for everyone | `server` | port (proposed) | adapt: ownership transfer is not in PLAN; confirm before porting |
| `apps/api/src/sharing/sharing.test.ts:468` | space sharing › in-app invites go to the verified address and email the link |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/api/src/slices/backupSlice.test.ts:91` | backup › createBackup › creates a pending backup with scheduled time |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:115` | backup › startBackup › marks backup as running and sets startedAt |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:130` | backup › startBackup › throws error if backup not found |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:138` | backup › completeBackup › marks backup as completed with size and duration |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:162` | backup › completeBackup › throws error if backup not found |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:177` | backup › failBackup › marks backup as failed with error message |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:196` | backup › failBackup › throws error if backup not found |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:204` | backup › getBackupsByTier › returns backups for specified tier in descending order |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:235` | backup › getBackupsByTier › returns empty array when no backups exist for tier |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:242` | backup › getCompletedBackupsByTier › returns only completed backups for specified tier |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:283` | backup › createBackupFile › creates a backup file record |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:327` | backup › getBackupFiles › returns all files for a backup |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:377` | backup › getBackupFiles › returns empty array when no files exist |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:384` | backup › getBackupFilesByTierAndTime › returns files for specified tier and scheduled time |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:443` | backup › deleteBackupWithFiles › deletes backup and all associated files |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:497` | backup › updateTierState › creates new tier state if it doesn't exist |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:523` | backup › updateTierState › updates existing tier state |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:554` | backup › updateTierState › tracks consecutive failures |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:583` | backup › updateTierState › manages backup in progress flag |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:609` | backup › getTierState › returns undefined when tier state doesn't exist |  | skip | cut: S3 backups |
| `apps/api/src/slices/backupSlice.test.ts:614` | backup › getTierState › returns tier state when it exists |  | skip | cut: S3 backups |
| `apps/api/src/start.test.ts:72` | API process › serves requests, then shuts down cleanly on %s |  | reference | informs server: graceful shutdown on signals |
| `apps/api/src/start.test.ts:94` | API process › exits with a failure when the server cannot start |  | reference | informs server: graceful shutdown on signals |
| `apps/api/src/subscriptionManager.test.ts:150` | InMemorySyncNotificationBus › isolates databases and stops delivery after unsubscribe | `server` | port (proposed) | adapt: in-process notification bus behind SSE |
| `apps/api/src/subscriptionManager.test.ts:170` | SubscriptionManager › starts and uses the backend supplied to its constructor |  | skip | fork deployment/config (Fly ids, env vars, OpenAPI docs page) |
| `apps/api/src/subscriptionManager.test.ts:200` | RedisSyncNotificationBus › starts only once when called concurrently |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:215` | RedisSyncNotificationBus › delivers notifications between instances on database-specific channels |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:248` | RedisSyncNotificationBus › shares one Redis subscription between local listeners |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:269` | RedisSyncNotificationBus › keeps a replacement subscription when final unsubscribe is still pending |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:306` | RedisSyncNotificationBus › waits for accepted subscription work before closing |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:338` | RedisSyncNotificationBus › continues processing after a Redis subscription fails |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:367` | RedisSyncNotificationBus › isolates Redis subscriber callback failures |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:397` | RedisSyncNotificationBus › restores active subscriptions after reconnecting |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:419` | RedisSyncNotificationBus › settles every restoration and drops channels that fail to restore |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:454` | RedisSyncNotificationBus › ignores malformed or mismatched Redis messages |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/subscriptionManager.test.ts:484` | RedisSyncNotificationBus › fails startup when Redis cannot connect |  | skip | cut: Redis; rate limiting not in PLAN |
| `apps/api/src/sync/actions.test.ts:257` | sync v4 actions › asks for incremental resend when the restored server cursor is behind |  | reference | restore with server cursor behind; IWillDo uses server_id re-send (PLAN §3) |
| `apps/api/src/sync/actions.test.ts:295` | sync v4 actions › keeps the server acknowledgement when the client applied revision rolls back |  | reference | cursor/ack semantics when the client rolls back |
| `apps/api/src/sync/actions.test.ts:331` | sync v4 actions › commits an upload and suppresses its exact canonical echo |  | reference | echo suppression of a client's own upload |
| `apps/api/src/sync/actions.test.ts:469` | sync v4 actions › returns a canonical correction even when it predates the feed cursor |  | reference | server canonical correction returned to the uploader |
| `apps/api/src/sync/actions.test.ts:577` | sync v4 actions › accepts a restore over a server tombstone and suppresses its echo |  | reference | restore over a server tombstone; IWillDo never resurrects `deleted` (PLAN §3) |
| `apps/api/src/sync/actions.test.ts:675` | sync v4 actions › commits a zero-change upload with a null cursor |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:726` | sync v4 actions › bounds the upload manifest chunk query |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:795` | sync v4 actions › initializes and stages an oversized download in bounded feed pages |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:874` | sync v4 actions › reclaims empty upload sessions at capacity only when available: %s |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:1022` | sync v4 actions › accumulates staging metrics through bounded index pages |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:1047` | sync v4 actions › acknowledges downloads and cleans transfer rows within a row budget |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/actions.test.ts:1103` | sync v4 actions › reports no remaining cleanup work after deleting the final sessions |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/maintenance.test.ts:72` | sync v4 maintenance › drains multiple expired sessions in one maintenance call |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/maintenance.test.ts:96` | sync v4 maintenance › logs one database failure and continues with later databases |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/maintenance.test.ts:118` | sync v4 maintenance › purges expired trash in space databases | `server` | port (proposed) | trash purge job; adapt: purge writes the `deleted` tombstone |
| `apps/api/src/sync/routes.test.ts:75` | sync v4 routes › checksums the exact frozen upload payload before parsing it |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/api/src/sync/routes.test.ts:327` | sync v4 routes › a member demoted to viewer can't get staged changes applied | `server` | port (proposed) | adapt: a removed member (no viewer role) gets 403 on sync |
| `apps/api/src/syncVersion.test.ts:13` | sync version enforcement › accepts version 16 |  | reference | informs the IWillDo `api_version` gate |
| `apps/api/src/syncVersion.test.ts:17` | sync version enforcement › rejects unsupported version %s |  | reference | informs the IWillDo `api_version` gate |
| `apps/api/src/syncVersion.test.ts:33` | sync version enforcement › serializes compatibility data from an unsupported router request |  | reference | informs the IWillDo `api_version` gate |
| `apps/api/src/todoist/importTodoist.test.ts:19` | todoistRecurrenceToRRule › %s → %s |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:37` | todoistRecurrenceToRRule › returns null for unrecognized patterns |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:63` | buildBackup › projects › maps all 4 projects |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:67` | buildBackup › projects › detects the inbox project |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:73` | buildBackup › projects › preserves project titles |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:78` | buildBackup › projects › generates sequential orderTokens |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:89` | buildBackup › projectSections › creates a default 'Tasks' section for each project |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:99` | buildBackup › projectSections › Test project has 4 sections (1 default + 3 sections) |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:113` | buildBackup › projectSections › sections within a project are ordered by sectionOrder |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:128` | buildBackup › tasks › all active non-recurring tasks have state 'todo' |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:145` | buildBackup › tasks › maps content → title and description → content |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:151` | buildBackup › tasks › tasks with no section go to default section |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:161` | buildBackup › tasks › tasks within a section are sorted by childOrder |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:182` | buildBackup › recurring tasks › creates a TaskTemplate for 'every day' recurring task |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:190` | buildBackup › recurring tasks › unrecognized recurrence patterns fall back to regular tasks |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:201` | buildBackup › daily lists › tasks with due dates create daily lists |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:205` | buildBackup › daily lists › daily list ids match their date keys |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:212` | buildBackup › daily lists › tasks with the same due date share a daily list |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/todoist/importTodoist.test.ts:220` | buildBackup › daily lists › each daily entry references a valid daily list |  | skip | cut: TickTick/Todoist import |
| `apps/api/src/tokenManagement.test.ts:46` | token management › lists, creates, and deletes the authenticated user's tokens | `server` | port (proposed) | adapt: agent tokens (PLAN §4) |
| `apps/api/src/tokenManagement.test.ts:70` | token management › connects an assistant with its own token and disconnects it | `server` | port (proposed) | adapt: agent tokens (PLAN §4) |
| `apps/api/src/tokenManagement.test.ts:127` | token management › does not allow deleting another user's token | `server` | port (proposed) | adapt: agent tokens (PLAN §4) |
| `apps/api/src/tokenManagement.test.ts:143` | token management › records and lists usage metadata when a token authenticates |  | reference | token usage metadata is not in PLAN |
| `apps/api/src/tokenManagement.test.ts:209` | token management › records the client IP only through a trusted reverse proxy |  | reference | client IP behind a trusted proxy is not in PLAN |
| `apps/web/src/components/Calendar/calendarDrag.test.ts:81` | calendar drag › drags the grabbed card while an earlier drop is still saving |  | skip | web-only UI |
| `apps/web/src/components/Calendar/calendarDrag.test.ts:96` | calendar drag › starts a touch drag after a long press and holds the page still |  | skip | web-only UI |
| `apps/web/src/components/Calendar/calendarDrag.test.ts:112` | calendar drag › leaves a touch that moves before the long press to scroll |  | skip | web-only UI |
| `apps/web/src/components/Calendar/calendarModel.test.ts:52` | calendar model › computes the visible dates of each view | `core` | port (proposed) | plan view: 14 days from Monday; adapt: drop day/week/month views |
| `apps/web/src/components/Calendar/calendarModel.test.ts:77` | calendar model › navigates by the view's period | `core` | port (proposed) | previous/next period; adapt: plan and Today only |
| `apps/web/src/components/Calendar/calendarModel.test.ts:89` | calendar model › titles the plan view relative to today | `core` | port (proposed) | plan view title |
| `apps/web/src/components/Calendar/calendarModel.test.ts:99` | calendar model › titles weeks with the year once, or both years across a boundary |  | skip | cut: week/month calendar views |
| `apps/web/src/components/Calendar/calendarModel.test.ts:107` | calendar model › sorts timed before untimed and done last | `core` | port (proposed) | done last; adapt: drop time ordering |
| `apps/web/src/components/Calendar/calendarModel.test.ts:124` | calendar model › lays out overlapping events side by side |  | skip | cut: times/durations |
| `apps/web/src/components/Calendar/calendarModel.test.ts:152` | calendar model › lists a day's events as each view shows them |  | skip | cut: times/durations |
| `apps/web/src/components/Calendar/calendarModel.test.ts:184` | calendar model › moves focus between calendar events |  | reference | focus movement across day columns (week/month grid); informs core focus |
| `apps/web/src/components/Calendar/calendarModel.test.ts:221` | calendar model › times a task added after or before an event |  | skip | cut: times/durations |
| `apps/web/src/components/Calendar/calendarModel.test.ts:231` | calendar model › places a card dropped in a plan day in the day's list order | `crates/domain/tests/ordering.rs::places_a_card_dropped_in_a_day_in_the_days_order` | ported | adapt: drops on day rows/columns; timed cards cut, projections are not drop targets |
| `apps/web/src/components/Comments/drafts.test.ts:12` | draftAfterFailedPost › puts the failed draft back in an empty box |  | skip | cut: comments |
| `apps/web/src/components/Comments/drafts.test.ts:17` | draftAfterFailedPost › keeps text typed since, after the failed draft |  | skip | cut: comments |
| `apps/web/src/components/ExternalEvents/externalEventsModel.test.ts:43` | externalEventsByDay › splits events across the local days they touch |  | skip | cut: calendars |
| `apps/web/src/components/Mindmap/mindmapLayout.test.ts:26` | layoutMindmap › places branches on their side without overlapping |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapLayout.test.ts:48` | layoutMindmap › a collapsed node hides and counts its descendants |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:56` | withDropGhosts › places placeholders where each drop lands |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:87` | dropIntentAt › nests in a node's middle and places siblings at its edges |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:112` | dropIntentAt › the pointer rests on the target or its placeholder |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:147` | dropIntentAt › refuses the dragged subtree and starts branches in empty space |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:220` | treeMoveOf › up and down swap with neighbors on the same side |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:231` | treeMoveOf › away from the root nests, toward it moves out or across |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:249` | treeMoveOf › a floating root stays put and its branches cross over under it |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:308` | range selection › follows reading order; only the full order enters collapsed nodes |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:325` | range selection › selects everything between two siblings, either way round |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:342` | floating roots › lay out around their own point |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:349` | floating roots › take drops like the center topic, and move when dragged to empty space |  | skip | cut: mindmaps |
| `apps/web/src/components/Mindmap/mindmapModel.test.ts:384` | floating roots › a branch dropped on empty space goes to the center topic only |  | skip | cut: mindmaps |
| `apps/web/src/components/RichText/filePaste.test.ts:12` | pastedFiles › %s |  | skip | cut: attachments |
| `apps/web/src/components/RichText/filePaste.test.ts:39` | pastedFiles › has nothing without a clipboard |  | skip | cut: attachments |
| `apps/web/src/components/RichText/pendingInserts.test.ts:43` | pending attachment inserts › stay put while text is typed elsewhere |  | skip | cut: attachments |
| `apps/web/src/components/RichText/pendingInserts.test.ts:52` | pending attachment inserts › go before text typed where they were pasted |  | skip | cut: attachments |
| `apps/web/src/components/RichText/pendingInserts.test.ts:58` | pending attachment inserts › replace only the text that was selected when pasting |  | skip | cut: attachments |
| `apps/web/src/components/RichText/pendingInserts.test.ts:66` | pending attachment inserts › are forgotten once inserted |  | skip | cut: attachments |
| `apps/web/src/components/RichText/pendingInserts.test.ts:74` | pending attachment inserts › report files inserted only once they are in the text |  | skip | cut: attachments |
| `apps/web/src/hooks/useGoogleFlow.test.ts:108` | Google sign-in flow › polls again as soon as the popup reports completion |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:139` | Google sign-in flow › tolerates two consecutive poll failures and resets after a success |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:171` | Google sign-in flow › ends the flow after three consecutive poll failures |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:187` | Google sign-in flow › reports an expired flow once polling outlives it |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:204` | Google sign-in flow › reports the server's error when the desktop browser returns no code |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:226` | Google sign-in flow › cancels a flow on the server once a cancelled begin request returns it |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/hooks/useGoogleFlow.test.ts:248` | Google sign-in flow › stops a %s flow after the session changed in another tab |  | skip | cut: Google sign-in / password accounts |
| `apps/web/src/instrument.test.ts:15` | Sentry activation › enables Sentry when a DSN is configured |  | skip | cut: telemetry |
| `apps/web/src/instrument.test.ts:19` | Sentry activation › does not enable Sentry without a DSN |  | skip | cut: telemetry |
| `apps/web/src/instrument.test.ts:25` | reports only the current authenticated account ID |  | skip | cut: telemetry |
| `apps/web/src/lib/analytics.test.ts:5` | web analytics activation › enables only on the hosted web app with a project token |  | skip | cut: telemetry |
| `apps/web/src/lib/analytics.test.ts:31` | web analytics activation › stays disabled in Electron and without a project token |  | skip | cut: telemetry |
| `apps/web/src/lib/demoData.test.ts:16` | generateDemoBackup › includes timed tasks with durations for the calendar |  | skip | web-only UI |
| `apps/web/src/lib/demoData.test.ts:45` | demo timeline › fills 120 days around today with 1-10 tasks, done only in the past |  | skip | web-only UI |
| `apps/web/src/lib/demoData.test.ts:85` | demo regeneration › reloads over an older demo without leaving its tasks behind |  | skip | web-only UI |
| `apps/web/src/lib/demoData.test.ts:106` | demo mindmaps › load with every node shown, linking tasks and notes that exist |  | skip | web-only UI |
| `apps/web/src/lib/dnd/models.test.ts:72` | drop target feedback › keeps row reordering available but suppresses its existing %s container | `core` | port (proposed) | adapt: drop-target eligibility exposed by the core for shell hover feedback |
| `apps/web/src/lib/dnd/models.test.ts:113` | drop target feedback › uses the eligible row for both its indicator and drop execution | `core` | port (proposed) | adapt: drop-target eligibility exposed by the core for shell hover feedback |
| `apps/web/src/lib/dnd/models.test.ts:132` | drop target feedback › rejects a completed row and highlights its eligible parent column | `core` | port (proposed) | adapt: drop-target eligibility exposed by the core for shell hover feedback |
| `apps/web/src/lib/dnd/models.test.ts:150` | drop target feedback › skips an unsupported checklist row and clears the parent indicator when an eligible child takes over | `core` | port (proposed) | adapt: drop-target eligibility exposed by the core for shell hover feedback |
| `apps/web/src/lib/dnd/models.test.ts:183` | drop target feedback › shows no indicator when neither the row nor its parent accepts the source | `core` | port (proposed) | adapt: drop-target eligibility exposed by the core for shell hover feedback |
| `apps/web/src/lib/dnd/models.test.ts:209` | drop target feedback › rejects malformed drag data: %j |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:39` | offline emoji cache › pauses all workers for Retry-After %s, then resumes missing images |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:77` | offline emoji cache › backs off when the manifest is rate limited too |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:91` | offline emoji cache › keeps completed images and resumes after a failed download on the next run |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:105` | offline emoji cache › closes the body of a failed response it does not retry |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:123` | offline emoji cache › lets downloads in flight finish when another one fails |  | skip | web-only UI |
| `apps/web/src/lib/emojiCache.test.ts:147` | offline emoji cache › uses a fallback delay for Retry-After %s and stops after repeated rate limits |  | skip | web-only UI |
| `apps/web/src/lib/taskTime.test.ts:10` | parseDuration › parses %j as %i minutes |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:28` | parseDuration › rejects %j |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:35` | parseDuration › parses its own formatted output |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:43` | parseTaskTime › parses %j as %s |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:63` | parseTaskTime › rejects %j |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:72` | formatTaskTime › keeps the stored hour and minute regardless of local time zone |  | skip | cut: times/durations |
| `apps/web/src/lib/taskTime.test.ts:85` | formatTaskTime › shows times in a skipped DST hour as stored |  | skip | cut: times/durations |
| `apps/web/src/store/attachments/transfers.test.ts:187` | attachment transfers › stores a new attachment when only getRandomValues is available |  | skip | cut: attachments |
| `apps/web/src/store/attachments/transfers.test.ts:204` | attachment transfers › downloads missing files, uploads pending ones, and drops deleted ones |  | skip | cut: attachments |
| `apps/web/src/store/attachments/transfers.test.ts:250` | attachment transfers › retries an upload whose row synced while it was refused |  | skip | cut: attachments |
| `apps/web/src/store/attachments/transfers.test.ts:274` | attachment transfers › keeps a refused upload's error after other files transfer, until the file comes back |  | skip | cut: attachments |
| `apps/web/src/store/attachments/transfers.test.ts:312` | attachment transfers › opens files from the server once the device is out of storage |  | skip | cut: attachments |
| `apps/web/src/store/attachments/transfers.test.ts:330` | attachment transfers › imports intact files, keeping local copies that match |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:8` | zip archive › reads back the files it wrote |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:27` | zip archive › reads archives written by other tools |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:40` | zip archive › rejects files that are not archives |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:68` | damaged zip archives › rejects an entry with %s |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:83` | damaged zip archives › rejects unknown compression |  | skip | cut: attachments |
| `apps/web/src/store/attachments/zipArchive.test.ts:88` | damaged zip archives › rejects a directory past the end |  | skip | cut: attachments |
| `apps/web/src/store/autoBackup.test.ts:86` | auto-backup › saves today's backup and prunes backups past the retention window |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/src/store/autoBackup.test.ts:108` | auto-backup › does not read the space again once today's backup exists |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/src/store/autoBackup.test.ts:120` | auto-backup › logs and closes the connection when $failure |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/src/store/autoBackup.test.ts:146` | auto-backup › backs up after five idle minutes, then waits for activity to arm again |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/src/store/autoBackup.test.ts:179` | auto-backup › reads the space afresh for every backup |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/src/store/crossTabChanges.test.ts:91` | cross-tab changes › broadcasts and wakes sync only after local changes are durable |  | reference | local changes broadcast only once durable; informs the runtime shared replica (PLAN §1) |
| `apps/web/src/store/crossTabChanges.test.ts:172` | cross-tab changes › publishes an applied server download without waking the local upload |  | reference | applied downloads reach other processes without waking upload; informs the runtime shared replica |
| `apps/web/src/store/crossTabChanges.test.ts:220` | cross-tab changes › publishes an externally persisted $itemsResidency row without creating a local echo |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/crossTabChanges.test.ts:436` | cross-tab changes › with changes kept in storage › takes another tab's stored pair for a record not in memory (leader: $leader) |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/crossTabChanges.test.ts:498` | cross-tab changes › with changes kept in storage › loads a viewed row's record with its stored row, so an edit keeps the other tab's field |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/crossTabChanges.test.ts:677` | cross-tab changes › with changes kept in storage › uploads another tab's stored record only with its stored row |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/crossTabChanges.test.ts:717` | cross-tab changes › with changes kept in storage › rereads held pairs after the preload replaces their rows |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/crossTabChanges.test.ts:736` | cross-tab changes › with changes kept in storage › uploads a received record stamped below a cursor the leader froze |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/focusSlice.test.ts:8` | keeps shortcuts disabled until every overlay enables them again | `core` | port (proposed) | shortcuts are disabled while any overlay is open |
| `apps/web/src/store/focusSlice.test.ts:20` | ignores a focus request after its row unmounts |  | skip | web-only UI |
| `apps/web/src/store/maintenance.test.ts:11` | store maintenance › runs after the initial delay, then every minute, until the store closes |  | skip | HyperDB internals |
| `apps/web/src/store/maintenance.test.ts:36` | store maintenance › logs a failed run and keeps the schedule going |  | skip | HyperDB internals |
| `apps/web/src/store/spaceAccess.test.ts:49` | read-only space guard › refuses local edits to synced tables but applies synced changes |  | skip | cut: viewer role |
| `apps/web/src/store/storeDbs.test.ts:85` | store database startup › builds the search index once inside the shared startup lock (interrupted: %s) |  | skip | HyperDB internals |
| `apps/web/src/store/storeDbs.test.ts:198` | store database startup › preloads rows written while preparing the persistent database |  | skip | HyperDB internals |
| `apps/web/src/store/storeDbs.test.ts:231` | store database startup › serializes the versioned migration check across tabs |  | skip | HyperDB internals |
| `apps/web/src/store/storeRegistry.test.ts:161` | store registry › tears down a failed startup so a retry runs a single sync loop |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/storeRegistry.test.ts:185` | store registry › rejects with the local database's own error |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/storeRegistry.test.ts:196` | store registry › merges other tabs' changes only after the deferred preload |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/storeRegistry.test.ts:215` | store registry › retries a failed deferred preload and merges only once it succeeds |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/storeRegistry.test.ts:240` | store registry › starts one store for concurrent calls with the same config |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/syncActions.test.ts:55` | sync v4 client actions › skips a stale download and lets the caller discard both transfers |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncActions.test.ts:143` | sync v4 client actions › persists the maximum locally covered cursor after applying a download |  | reference | persist the cursor only after a durable apply; informs store |
| `apps/web/src/store/syncActions.test.ts:242` | sync v4 client actions › cleans stale download sessions without removing active ones |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncClock.test.ts:98` | persisted startup clock › completes and reopens cached tasks with their stats and sync changes before returning |  | skip | HyperDB internals |
| `apps/web/src/store/syncClock.test.ts:188` | persisted startup clock › makes the first local write observe a newer sync-state clock | `crates/store/tests/device.rs::load_never_returns_a_clock_behind_a_stored_stamp` | ported | local edits are stamped after the clocks they overwrite |
| `apps/web/src/store/syncClock.test.ts:221` | persisted startup clock › stamps an edit after the clocks of the record it overwrites (%s) | `crates/store/tests/device.rs::an_edit_is_stamped_after_the_register_it_overwrites` | ported | adapt: another process of the shared desktop replica, observed through `changes_since` |
| `apps/web/src/store/syncCompatibility.test.ts:8` | sync compatibility client helpers › recognizes version errors from queries and subscriptions |  | reference | version errors become an update-required sync status; informs core |
| `apps/web/src/store/syncCompatibility.test.ts:17` | sync compatibility client helpers › includes the current version in cross-tab channels |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/syncer.test.ts:212` | sync status › reports real session stages and marks success only after apply | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:242` | sync status › keeps the last successful time through a connection failure and recovers | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:266` | sync status › runs a never-synced database's first session at once and ends initial sync when it finishes | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:278` | sync status › ends initial sync when the first session fails | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:289` | sync status › syncNow ignores a session that was already running | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:319` | sync status › syncNow rejects when its session fails | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:334` | sync status › retries a space the server did not know yet once the user database syncs |  | skip | fork per-user databases; IWillDo keeps membership in the server store |
| `apps/web/src/store/syncer.test.ts:376` | sync status › tracks staged download batches and waits for acknowledgement before success |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:437` | sync status › aborts the in-flight session and keeps update-required status | `core` | port (proposed) | sync status and orchestration (PLAN §5 matrix row) |
| `apps/web/src/store/syncer.test.ts:460` | sync status › stops the previous loop before a leader handoff starts the next one |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/syncer.test.ts:505` | sync status › waits for a local transaction to finish when %s |  | skip | HyperDB internals |
| `apps/web/src/store/syncer.test.ts:558` | sync status › times out and aborts a request that stalls %s, then reports a retryable error | `core` | port (proposed) | adapt: request timeout becomes a retryable error (runtime Http) |
| `apps/web/src/store/syncer.test.ts:593` | sync status › does not report a deferred or discarded transfer as a successful sync |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:608` | sync status › shares the leader's status with a new tab and wakes the leader for follower writes |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/syncer.test.ts:632` | sync status › uploads a follower write after delayed change delivery without waiting for a poll |  | skip | web multi-tab (leader tab, cross-tab channel) |
| `apps/web/src/store/syncer.test.ts:797` | sync v4 request recovery › uploads a new space with valid checksums when Web Crypto is unavailable |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:849` | sync v4 request recovery › keeps the HTTP status when the error body cannot be read |  | reference | keep the HTTP status when an error body can't be read; informs runtime |
| `apps/web/src/store/syncer.test.ts:869` | sync v4 request recovery › waits for durable download apply before acknowledging the server | `crates/store/tests/device.rs::the_cursor_moves_only_with_a_durable_apply` | ported | adapt: `apply_response` stores the cursor in the transaction that merges the changes |
| `apps/web/src/store/syncer.test.ts:928` | sync v4 request recovery › wakes a fresh session when a resumed upload predates local changes |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:1004` | sync v4 request recovery › restarts only a resumed upload that received an actual 404 |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:1033` | sync v4 request recovery › restarts for only the dedicated cursor advancement conflict |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:1060` | sync v4 request recovery › discards a cursor-advanced upload and succeeds after a fresh handshake |  | skip | fork sync v4 transport (sessions, staging, chunked uploads); PLAN §3 protocol differs |
| `apps/web/src/store/syncer.test.ts:1142` | syncer notification baseline › does not rerun for a notification the session already covered | `core` | port (proposed) | adapt: SSE hint with `seq` <= cursor starts no sync |
| `apps/web/src/store/syncer.test.ts:1163` | syncer notification baseline › resubscribes after a failed subscription once a session completes | `core` | port (proposed) | adapt: SSE reconnect after a failed subscription |
| `apps/web/src/store/syncer.test.ts:1195` | syncer notification baseline › spaces out sessions woken by repeated subscription starts | `core` | port (proposed) | adapt: debounce repeated wake-ups |
| `apps/web/src/store/syncer.test.ts:1228` | syncer notification baseline › preserves a WebSocket notification emitted while sync is pending | `core` | port (proposed) | adapt: an SSE hint arriving mid-sync is not lost |
| `apps/web/src/store/syncer.test.ts:1234` | syncer notification baseline › preserves a local notification emitted while sync is pending | `core` | port (proposed) | a local edit arriving mid-sync is not lost |
| `apps/web/src/store/undo.test.ts:96` | replayHistory › keeps sync merges out of history | `core` | port (proposed) | undo/redo |
| `apps/web/src/store/undo.test.ts:105` | replayHistory › runs presses in order while a replay waits on persistence | `core` | port (proposed) | undo/redo |
| `apps/web/src/store/undo.test.ts:126` | replayHistory › drops a conflicting step and moves on to the one before it | `core` | port (proposed) | undo/redo |
| `apps/web/src/store/undo.test.ts:151` | withUndoToast › offers undo only while the delete is the latest step | `core` | port (proposed) | undo/redo |
| `apps/web/src/store/undo.test.ts:198` | withUndoToast › names a task replaced by a note as converted, not deleted |  | skip | cut: notes |
| `apps/web/src/store/undo.test.ts:210` | withUndoToast › names a deleted checklist item, and undo restores its text | `core` | port (proposed) | undo/redo |
| `apps/web/src/store/undo.test.ts:238` | withUndoToast › names a deleted comment, and undo restores it |  | skip | cut: comments |
| `apps/web/src/utils/State.test.ts:6` | State.waitFor › resolves at once when the current value already matches |  | skip | web-only UI |
| `apps/web/src/utils/State.test.ts:13` | State.waitFor › resumes after the matching set() returns, not inside it |  | skip | web-only UI |
| `apps/web/src/utils/State.test.ts:34` | State.waitFor › stops listening when interrupted |  | skip | web-only UI |
| `apps/web/e2e/account-email.spec.ts` | (spec file, all tests) |  | skip | cut: password/email auth (email delivery, feedback) |
| `apps/web/e2e/api-token.spec.ts` | (spec file, all tests) |  | reference | agent tokens, plus re-send after server history loss and local DB loss; informs testkit scenarios |
| `apps/web/e2e/attachment-storage.spec.ts` | (spec file, all tests) |  | skip | cut: attachments |
| `apps/web/e2e/attachments.spec.ts` | (spec file, all tests) |  | skip | cut: attachments |
| `apps/web/e2e/auth.spec.ts` | (spec file, all tests) |  | skip | cut: password/email auth |
| `apps/web/e2e/backup-restore.spec.ts` | (spec file, all tests) |  | skip | cut: JSON backup/restore (not in PLAN §0 kept list) |
| `apps/web/e2e/calendar-events.spec.ts` | (spec file, all tests) |  | skip | cut: calendars |
| `apps/web/e2e/calendar.spec.ts` | (spec file, all tests) |  | skip | cut: times/durations (calendar time grid) |
| `apps/web/e2e/comments.spec.ts` | (spec file, all tests) |  | skip | cut: comments |
| `apps/web/e2e/cross-tab-sync.spec.ts` | (spec file, all tests) |  | reference | offline write visible in another tab; informs the shared desktop replica test |
| `apps/web/e2e/drag-and-drop.spec.ts` | (spec file, all tests) |  | reference | drag scenarios (sidebar Inbox drop, eligible-row indicator, reorder); informs gpui/Compose drag tests |
| `apps/web/e2e/google-auth.spec.ts` | (spec file, all tests) |  | skip | cut: Google sign-in / password accounts |
| `apps/web/e2e/hyperdb-devtool.spec.ts` | (spec file, all tests) |  | skip | HyperDB internals |
| `apps/web/e2e/instant-task-creation.spec.ts` | (spec file, all tests) |  | skip | HyperDB internals (in-memory trace of task creation) |
| `apps/web/e2e/item-page.spec.ts` | (spec file, all tests) |  | reference | task detail page; informs the detail pane (note conversion parts cut) |
| `apps/web/e2e/keyboard-workflow.spec.ts` | (spec file, all tests) |  | reference | keyboard-only planning loop and `?` shortcut guide; informs the default keymap |
| `apps/web/e2e/mindmap.spec.ts` | (spec file, all tests) |  | skip | cut: mindmaps |
| `apps/web/e2e/multi-tab-sync.spec.ts` | (spec file, all tests) |  | reference | change from another device shows everywhere; informs multi-device sync e2e (leader parts are web-only) |
| `apps/web/e2e/offline-local-first.spec.ts` | (spec file, all tests) |  | reference | offline writes survive reconnect; informs T3 offline flapping |
| `apps/web/e2e/project-organization.spec.ts` | (spec file, all tests) |  | reference | moved task stays in place until focus leaves; projects and moves between them |
| `apps/web/e2e/projects-panel.spec.ts` | (spec file, all tests) |  | skip | web-only UI |
| `apps/web/e2e/public-link.spec.ts` | (spec file, all tests) |  | skip | cut: public links |
| `apps/web/e2e/quick-add.spec.ts` | (spec file, all tests) |  | reference | quick add defaults to the current project and date; informs quick capture |
| `apps/web/e2e/recurring-task.spec.ts` | (spec file, all tests) |  | reference | convert task to template; preview upcoming occurrences |
| `apps/web/e2e/rich-text.spec.ts` | (spec file, all tests) |  | skip | cut: Yjs rich text |
| `apps/web/e2e/scheduling.spec.ts` | (spec file, all tests) |  | reference | schedule an Inbox task for Today and clear it (time-picker parts cut) |
| `apps/web/e2e/scroll-area.spec.ts` | (spec file, all tests) |  | skip | web-only UI |
| `apps/web/e2e/search.spec.ts` | (spec file, all tests) |  | reference | search in any script, open with `/` (note parts cut) |
| `apps/web/e2e/sidebar-toggle.spec.ts` | (spec file, all tests) |  | skip | web-only UI |
| `apps/web/e2e/spaces.spec.ts` | (spec file, all tests) |  | reference | delete a space |
| `apps/web/e2e/stash-workflow.spec.ts` | (spec file, all tests) |  | reference | stash focus, Ctrl+h into the stash, details of a stashed task; informs keymap |
| `apps/web/e2e/sync-indicator.spec.ts` | (spec file, all tests) |  | reference | sync stages, last success, offline recovery; informs core sync status |
| `apps/web/e2e/task-details-checklist.spec.ts` | (spec file, all tests) |  | reference | task details and checklist; destructive shortcuts suppressed while editing |
| `apps/web/e2e/task-lifecycle.spec.ts` | (spec file, all tests) |  | reference | create, edit, toggle, delete, restore across Today and Inbox |
| `apps/web/e2e/task-persistence.spec.ts` | (spec file, all tests) |  | reference | today's task survives reload |
| `apps/web/e2e/ticktick-import.spec.ts` | (spec file, all tests) |  | skip | cut: TickTick/Todoist import |
| `apps/web/e2e/timeline.spec.ts` | (spec file, all tests) |  | reference | days board: Monday start, keyboard moves across days; informs the plan view |
| `apps/web/e2e/popup/popup.spec.ts` | (spec file, all tests) |  | reference | desktop quick-add popup creates inbox tasks; informs `iwilldo-desktop --quick-add` |
