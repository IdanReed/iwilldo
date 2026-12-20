# M1 · A-sync: registers, merge, DeviceStore and ServerStore

Read `docs/briefs/README.md` first. Then PLAN.md §3 (Data and sync), §4 (agent tokens, membership); `docs/adr/0002-domain-sync-contract.md` (the contract: §Registers, §Sync protocol, §Store signatures); and the plumbing reference, Idid's `habits-sync` and `habits-store` (`~/local/projects/uhabits-clone/crates/{sync,store}`, its ADR 0004 with Amendment 1), which this generalises from one user's habits to spaces and six entity kinds. `docs/fork/sync.md` describes the fork's protocol for contrast (we don't copy it).

## Goal

Implement `crates/sync` (merge rule, `SpaceReplica`, validation) and `crates/store` (`DeviceStore`, `ServerStore`) behind the signatures in the contract, with the convergence properties PLAN §3 lists as proptests at ≥ 10 000 cases.

`iwilldo-domain`'s operations are being implemented in parallel (A-domain-core, A-domain-rec). You need only its types, `SpaceData::apply` (for `SpaceReplica::materialize`; until it merges, test `materialize` only lightly or after rebasing), `recurrence::validate_rule` (for validation; same) and `order_key` validity. Rebase on main when those merge (the orchestrator will tell you).

## You own

- `crates/sync/` and `crates/store/` (bodies, private modules, tests, schema/migration SQL files).
- The `docs/test-port.md` rows proposed for `sync`/`store` (status `ported`/`skip` + "Ported to").
- `docs/sync.md` (new): the developer guide to the protocol and stores (schema, transactions, identity rules, the local feed).

Read-only: the public signatures in `crates/sync/src/lib.rs`, `replica.rs`, `validate.rs` and `crates/store/src/lib.rs` (implement them; request changes in your report; you may add public helpers), everything else.

## Requirements

- **Merge rule** (`wins`): as documented, including value tie-breaking on equal HLCs and tombstones that are final. Proptests (≥ 10 000 cases, `PROPTEST_CASES=10000`): commutative, associative, idempotent merge; any interleaving of local ops and syncs across N replicas and the server converges (Idid's convergence harness, generalised: random spaces, kinds, fields, deletes, duplicated and reordered deliveries); re-push is idempotent; a tombstone survives any concurrent edit; a composite `home`/`day` move is never split; generated stamps lose to any real edit.
- **Validation**: every bound in `Change::validate`'s doc; unit tests per bound; the server rejects the whole request on one invalid change.
- **DeviceStore**: schema with migrations (`user_version`), WAL + `busy_timeout`; outbox, cursors per space, server and dataset ids, prefs, `local_seq` bumped on every write, `changes_since` for other processes, `apply_response`'s dataset → server-id → merge order in one transaction, the outbox export file on a dataset change (JSON lines of the discarded changes), `reset`. Tests include two `DeviceStore`s on one file (two connections, as two processes would have) seeing each other's writes through `changes_since`.
- **ServerStore**: users by `sub` (binding imported users by email on first sign-in), profiles from user records, spaces/members/roles, invites by username bound at `upsert_user`, agents with SHA-256 token hashes (never the token), per-space logs with monotonic `seq` keeping only the newest winning change per register, `sync` per the ADR (membership check per space → `forbidden`, unknown spaces from 0, profiles/agents/memberships in the response), `apply_server_changes`, `log_since`, `space_replica`, server-id rotation triggers (begin/end serving marker, cursor past the log's end, manual), `reset_dataset`, `import_dataset` (replaces everything, new dataset id). Tests: per-space isolation (a member of space A can never read or write space B), invites, agent token lookup and revocation, identity rotation scenarios from Idid's Amendment 1.
- A server ↔ two devices in-process test: both devices converge with the server through `sync` + `apply_response`, including a dataset reset (devices export, discard and re-pull, and never re-send old data).

## Verify

- T0 per crate; `PROPTEST_CASES=10000 cargo nextest run -p iwilldo-sync -p iwilldo-store` (report the case count and time).
- T1: `nix flake check -L` green on your branch rebased on `main` (the proptests run there at their default case count; keep T1 under a few minutes).

## Done when

- No `todo!()` left in your crates; T1 green with pass counts; the 10k-case proptest run green with its numbers; `docs/sync.md` written.
