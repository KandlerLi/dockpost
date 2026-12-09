CREATE TABLE calendar (
    account    TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id  TEXT NOT NULL,
    name       TEXT NOT NULL,
    color      TEXT,
    is_default INTEGER NOT NULL,
    read_only  INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;

-- One row per occurrence (ADR 5). All-day events keep their dates as midnight UTC.
CREATE TABLE event (
    account     TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    remote_id   TEXT NOT NULL,
    calendar    TEXT NOT NULL,
    series      TEXT,
    title       TEXT NOT NULL,
    location    TEXT NOT NULL,
    description TEXT NOT NULL,
    all_day     INTEGER NOT NULL,
    start_ms    INTEGER NOT NULL,
    end_ms      INTEGER NOT NULL,
    time_zone   TEXT,
    busy        INTEGER NOT NULL,
    PRIMARY KEY (account, remote_id)
) STRICT;

CREATE INDEX event_by_start ON event (start_ms);
