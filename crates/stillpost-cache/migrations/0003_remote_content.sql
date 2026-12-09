-- Senders whose messages may load remote images.
CREATE TABLE remote_content_sender (
    account TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    email   TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (account, email)
) STRICT;
