-- Each add-on's own settings, as JSON values by key.
CREATE TABLE addon_storage (
    addon TEXT NOT NULL,
    key   TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (addon, key)
) STRICT;
