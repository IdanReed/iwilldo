-- Server schema v1 (ADR 0002 §Store signatures, docs/sync.md).
-- Ids are hyphenated lowercase UUID strings; HLC nodes (u64) are stored
-- bit-cast to INTEGER and compared in Rust, never in SQL.

-- One row: the database identity (server_id), the data identity
-- (dataset_id) and whether a server process has it open.
CREATE TABLE meta (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    server_id  TEXT NOT NULL,
    dataset_id TEXT NOT NULL,
    serving    INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Users by OIDC subject; an imported user has no subject until their first
-- sign-in binds it by email.
CREATE TABLE users (
    id       TEXT PRIMARY KEY,
    sub      TEXT UNIQUE,
    username TEXT NOT NULL,
    email    TEXT NOT NULL,
    name     TEXT NOT NULL,
    color    TEXT
) STRICT, WITHOUT ROWID;
CREATE INDEX users_by_email ON users (email COLLATE NOCASE);

-- A space and its log position (the seq of its newest log entry).
CREATE TABLE spaces (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    seq  INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;

-- Memberships. Removed members keep their row (active = 0), so their
-- profiles still resolve for the space's other members.
CREATE TABLE members (
    space   TEXT NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id),
    role    TEXT NOT NULL CHECK (role IN ('owner', 'member')),
    active  INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (space, user_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX members_by_user ON members (user_id);

-- Invites by Authentik username, bound at that user's next request.
CREATE TABLE invites (
    space      TEXT NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    username   TEXT NOT NULL,
    invited_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (space, username)
) STRICT, WITHOUT ROWID;
CREATE INDEX invites_by_username ON invites (username);

-- Agents (MCP/REST identities of a user). Revoked agents keep their row.
CREATE TABLE agents (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users (id),
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    revoked    INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;
CREATE INDEX agents_by_user ON agents (user_id);

-- SHA-256 hashes of agent tokens (tokens are never stored).
CREATE TABLE agent_tokens (
    hash  BLOB PRIMARY KEY CHECK (length(hash) = 32),
    agent TEXT NOT NULL REFERENCES agents (id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

-- An id's kind and whether its tombstone won.
CREATE TABLE entities (
    space   TEXT NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    id      TEXT NOT NULL,
    kind    TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (space, id)
) STRICT, WITHOUT ROWID;

-- The registers are the log: each row is the newest winning change of one
-- register, under the seq it was appended with, so a pull from 0 is exactly
-- the state, and a tombstone's other registers leave the log.
CREATE TABLE registers (
    space       TEXT NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    id          TEXT NOT NULL,
    field       TEXT NOT NULL,
    value       TEXT NOT NULL,
    hlc_wall    INTEGER NOT NULL,
    hlc_counter INTEGER NOT NULL,
    hlc_node    INTEGER NOT NULL,
    seq         INTEGER NOT NULL,
    PRIMARY KEY (space, id, field)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX registers_log ON registers (space, seq);
