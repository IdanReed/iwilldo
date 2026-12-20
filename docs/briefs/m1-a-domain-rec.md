# M1 · A-domain-rec: recurrence, search, quick capture

Read `docs/briefs/README.md` first. Then PLAN.md §3, §5; `docs/adr/0002-domain-sync-contract.md` (the contract); `docs/deviations.md` (rec-1..rec-4); and the fork survey: `docs/fork/recurrence.md`, `trash-search-undo.md` §2 (search), `data-model.md`. The survey cites the fork (`~/local/projects/Ido` @ `251ba447`, read-only) by `path:line`.

## Goal

Implement the bodies of `crates/domain/src/recurrence.rs`, `search.rs` and `capture.rs`, and port the fork's `taskTemplates` and `search` tests. T4 (M2) diffs generation and search results against the fork, so match it exactly except where the deviations say otherwise.

A parallel track, **A-domain-core**, owns `space.rs` (`SpaceData::apply`), `ops.rs`, `drop.rs`, `query.rs` and `order_key.rs`; until it merges, those are `todo!()`. Build test `SpaceData`s directly from the entity structs (its fields are public), not through `apply`; a test helper module of your own is fine.

## You own

- `crates/domain/src/recurrence.rs`, `search.rs`, `capture.rs`, and new private modules they need.
- `crates/domain/Cargo.toml` dependencies (add `rrule = "=0.14.0"` per ADR 0001, and what search needs, e.g. `unicode-normalization`, `unicode-script`; pin new crates with `=` only if ADR 0001 lists them, otherwise a normal caret requirement).
- `crates/domain/tests/recurrence_*.rs`, `search_*.rs`, `capture_*.rs`.
- The `docs/test-port.md` rows for `taskTemplates.test.ts`, `search.test.ts` and any other recurrence/search tests (status `ported`/`skip` + "Ported to").

## Requirements

- **Recurrence** exactly as the module doc says: daily-or-coarser RRULEs (with or without `RRULE:`, DTSTART ignored, `UNTIL` an inclusive local date), the fork's "abstract UTC day" semantics (`recurrence.md` §3), the catch-up window and checkpoint (§4.3), instance ids (`ids::instance_id`), deterministic generated values and keys (`instance_home_key`: after the template, later dates closer to it; `instance_day_key`: top of the day), the template-then-project assignee rule, never regenerating an id the space knows (`SpaceData::knows`). `upcoming` as documented. `rule_text` readable English for the shells.
- Port `taskTemplates.test.ts` (everything not about cut features; the DST/sub-daily ones become rejection tests per rec-4) and add property tests: generation is idempotent (a second run on the applied result generates nothing), two replicas generating from the same state produce identical writes, an edit stamped after generation always survives (state that in terms of `generate_due` + `SpaceData::knows`).
- **Search**: the fork's tokenizer (port its test table verbatim), AND-of-prefixes matching, phrases for unsegmented runs, the 500-row candidate cap, BM25F ranking with the fork's constants and tie order, over live tasks only. Port `search.test.ts`; if you drop the Korean open-syllable range, add deviation `search-1` in your report.
- **Quick capture** per the module doc, with unit tests for every token form, quoting, prefix matching, unknown project/section warnings, and `@weekday` edge cases (today is that weekday → next week).

## Verify

- T0: `cargo nextest run -p iwilldo-domain` (your tests), clippy `-D warnings`, fmt.
- T1: `nix flake check -L` green on your branch rebased on `main`.

## Done when

- No `todo!()` left in your files; T1 green with pass counts; the test-port rows in your area are `ported` or `skip` with reasons, with totals in your report.
