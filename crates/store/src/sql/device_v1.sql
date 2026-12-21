-- Device schema v1 (ADR 0002 §Store signatures, docs/sync.md).
-- Ids are hyphenated lowercase UUID strings; HLC nodes (u64) are stored
-- bit-cast to INTEGER and compared in Rust, never in SQL.

-- One row: the install's identity, clock, server identities, the local
-- change feed position and the last response's server-owned data (JSON).
CREATE TABLE meta (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    node        INTEGER NOT NULL,
    hlc_wall    INTEGER NOT NULL DEFAULT 0,
    hlc_counter INTEGER NOT NULL DEFAULT 0,
    server_id   TEXT NOT NULL DEFAULT '',
    dataset_id  TEXT NOT NULL DEFAULT '',
    -- Bumped by every winning register write (the feed of changes_since).
    local_seq   INTEGER NOT NULL DEFAULT 0,
    -- The local_seq of the last reset, dataset replacement, dropped space
    -- or server-owned data change: readers behind it reload fully.
    reload_seq  INTEGER NOT NULL DEFAULT 0,
    memberships TEXT NOT NULL DEFAULT '[]',
    profiles    TEXT NOT NULL DEFAULT '[]',
    agents      TEXT NOT NULL DEFAULT '[]'
) STRICT;

-- Every space the device holds, with its log cursor on the server.
CREATE TABLE spaces (
    space  TEXT PRIMARY KEY,
    cursor INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;

-- An id's kind and whether its tombstone won (kind check, final tombstones).
CREATE TABLE entities (
    space   TEXT NOT NULL,
    id      TEXT NOT NULL,
    kind    TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;

-- One LWW register per (space, id, field): `field` is the FieldKey string
-- ("task.home"), `value` the whole `Field` as JSON. `seq` is the local_seq
-- of the write that put the value there.
CREATE TABLE registers (
    space       TEXT NOT NULL,
    id          TEXT NOT NULL,
    field       TEXT NOT NULL,
    value       TEXT NOT NULL,
    hlc_wall    INTEGER NOT NULL,
    hlc_counter INTEGER NOT NULL,
    hlc_node    INTEGER NOT NULL,
    seq         INTEGER NOT NULL,
    PRIMARY KEY (space, id, field)
) STRICT, WITHOUT ROWID;
CREATE INDEX registers_by_seq ON registers (seq);

-- Unacknowledged local changes. AUTOINCREMENT: ids are never reused, so a
-- late ack never drops a change that wasn't sent.
CREATE TABLE outbox (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    space  TEXT NOT NULL,
    change TEXT NOT NULL
) STRICT;

-- Per-device preferences (never synced).
CREATE TABLE prefs (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;
