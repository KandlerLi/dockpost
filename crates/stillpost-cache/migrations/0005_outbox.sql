-- Messages being written, kept here first; `remote_id` is their copy on the server.
CREATE TABLE draft (
    id            TEXT NOT NULL,
    account       TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    message       TEXT NOT NULL,
    remote_id     TEXT,
    saved         INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (account, id)
) STRICT;

-- Changes and messages waiting for the server, replayed in order.
CREATE TABLE outbox (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    account  TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    kind     TEXT NOT NULL,
    payload  TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    error    TEXT,
    failed   INTEGER NOT NULL DEFAULT 0
) STRICT;
