-- Providers are named by their add-on ID; the only provider so far served JMAP.
UPDATE account SET provider = 'stillpost.jmap' WHERE provider = 'jmap';

-- What each account offers, and whether the user uses it.
CREATE TABLE account_contract (
    account  TEXT NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    contract TEXT NOT NULL,
    enabled  INTEGER NOT NULL,
    PRIMARY KEY (account, contract)
) STRICT;

INSERT INTO account_contract (account, contract, enabled) SELECT id, 'mail.store', 1 FROM account;
