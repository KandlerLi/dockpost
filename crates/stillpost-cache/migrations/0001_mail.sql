CREATE TABLE account (
    id        TEXT PRIMARY KEY,
    provider  TEXT NOT NULL,
    remote_id TEXT NOT NULL,
    name      TEXT NOT NULL
) STRICT;

-- One opaque provider state per account and collection, such as "Email" or a folder's delta link.
CREATE TABLE sync_state (
    account    TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    collection TEXT NOT NULL,
    state      TEXT NOT NULL,
    PRIMARY KEY (account, collection)
) STRICT;

CREATE TABLE mailbox (
    account    TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id  TEXT NOT NULL,
    name       TEXT NOT NULL,
    parent     TEXT,
    role       TEXT,
    sort_order INTEGER NOT NULL,
    total      INTEGER NOT NULL,
    unread     INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;

CREATE TABLE email (
    account        TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id      TEXT NOT NULL,
    thread         TEXT NOT NULL,
    seen           INTEGER NOT NULL,
    flagged        INTEGER NOT NULL,
    answered       INTEGER NOT NULL,
    draft          INTEGER NOT NULL,
    subject        TEXT NOT NULL,
    received_at_ms INTEGER NOT NULL,
    preview        TEXT NOT NULL,
    size           INTEGER NOT NULL,
    has_attachment INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;

-- No foreign key to mailbox: an email may arrive before the mailbox it is filed in.
CREATE TABLE email_mailbox (
    account TEXT NOT NULL,
    email   TEXT NOT NULL,
    mailbox TEXT NOT NULL,
    PRIMARY KEY (account, email, mailbox),
    FOREIGN KEY (account, email) REFERENCES email (account, remote_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX email_mailbox_by_mailbox ON email_mailbox (account, mailbox);

CREATE TABLE email_address (
    account  TEXT NOT NULL,
    email    TEXT NOT NULL,
    field    TEXT NOT NULL CHECK (field IN ('from', 'to')),
    position INTEGER NOT NULL,
    name     TEXT,
    address  TEXT NOT NULL,
    PRIMARY KEY (account, email, field, position),
    FOREIGN KEY (account, email) REFERENCES email (account, remote_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE attachment (
    account    TEXT NOT NULL,
    email      TEXT NOT NULL,
    position   INTEGER NOT NULL,
    remote_id  TEXT NOT NULL,
    name       TEXT,
    media_type TEXT NOT NULL,
    size       INTEGER NOT NULL,
    inline     INTEGER NOT NULL,
    PRIMARY KEY (account, email, position),
    FOREIGN KEY (account, email) REFERENCES email (account, remote_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE thread_email (
    account  TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    thread   TEXT NOT NULL,
    position INTEGER NOT NULL,
    email    TEXT NOT NULL,
    PRIMARY KEY (account, thread, position)
) STRICT;
