CREATE TABLE task_list (
    account    TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id  TEXT NOT NULL,
    name       TEXT NOT NULL,
    is_default INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;

CREATE TABLE task (
    account   TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id TEXT NOT NULL,
    list      TEXT NOT NULL,
    title     TEXT NOT NULL,
    notes     TEXT NOT NULL,
    due       TEXT,
    done      INTEGER NOT NULL,
    important INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;
