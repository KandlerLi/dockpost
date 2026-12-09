//! A provider for the add-on host's tests: the account's remote id picks how it
//! misbehaves (`loop`, `allocate`); any other id syncs nothing, successfully. Signing in
//! offers `org.example.tickets`, a contract that is not mail. `database` counts its
//! syncs in its own database and reports the count as a mailbox's `total`, and whether
//! reaching another database failed as its `unread` (1).

wit_bindgen::generate!({ world: "provider", path: "../../wit" });

use exports::stillpost::mail::account::{self, SignedIn};
use exports::stillpost::mail::store::{self, Account, Changes, Error, States};
use stillpost::mail::{database, http};

struct Test;

impl account::Guest for Test {
    /// The server's answer is the account's name.
    fn sign_in(server: String) -> Result<SignedIn, account::Error> {
        let request = http::Request {
            method: http::Method::Get,
            url: server.clone(),
            body: None,
        };
        let response =
            http::send(&request).map_err(|e| account::Error::Failed(format!("{e:?}")))?;
        match response.status {
            200 => Ok(SignedIn {
                remote_id: "me".to_owned(),
                name: response.body.trim().to_owned(),
                server,
                contracts: vec!["org.example.tickets".to_owned()],
            }),
            401 => Err(account::Error::Unauthorized),
            status => Err(account::Error::Failed(format!("HTTP {status}"))),
        }
    }
}

impl store::Guest for Test {
    fn sync(account: Account, states: States) -> Result<Changes, Error> {
        match account.remote_id.as_str() {
            "loop" => loop {
                std::hint::black_box(());
            },
            "database" => {
                database::execute("CREATE TABLE IF NOT EXISTS visit (at INTEGER)", &[])
                    .map_err(Error::Failed)?;
                database::execute("INSERT INTO visit VALUES (1)", &[]).map_err(Error::Failed)?;
                let rows =
                    database::query("SELECT count(*) FROM visit", &[]).map_err(Error::Failed)?;
                let Some(database::Value::Integer(count)) = rows.rows[0].first().cloned() else {
                    return Err(Error::Failed("no count".to_owned()));
                };
                let escaped = database::query("SELECT * FROM account", &[]).is_ok()
                    || database::execute("ATTACH DATABASE 'cache.db' AS cache", &[]).is_ok();
                Ok(Changes {
                    mailboxes_complete: false,
                    mailboxes: vec![store::Mailbox {
                        id: "visits".to_owned(),
                        name: "visits".to_owned(),
                        parent: None,
                        role: None,
                        sort_order: 0,
                        total: count as u64,
                        unread: u64::from(!escaped),
                    }],
                    removed_mailboxes: Vec::new(),
                    emails_reset: false,
                    emails: Vec::new(),
                    removed_emails: Vec::new(),
                    states,
                    more: false,
                })
            }
            "allocate" => {
                let mut held = Vec::new();
                loop {
                    held.push(std::hint::black_box(vec![1_u8; 1 << 20]));
                }
            }
            _ => Ok(Changes {
                mailboxes_complete: false,
                mailboxes: Vec::new(),
                removed_mailboxes: Vec::new(),
                emails_reset: false,
                emails: Vec::new(),
                removed_emails: Vec::new(),
                states,
                more: false,
            }),
        }
    }

    fn body(_: Account, _: String) -> Result<Option<store::MessageBody>, Error> {
        Ok(None)
    }

    fn update(_: Account, _: String, _: store::EmailUpdate) -> Result<(), Error> {
        Ok(())
    }

    fn save_draft(_: Account, _: store::Outgoing) -> Result<String, Error> {
        Ok(String::new())
    }

    fn submit(_: Account, _: store::Outgoing) -> Result<(), Error> {
        Ok(())
    }

    fn remove(_: Account, _: String) -> Result<(), Error> {
        Ok(())
    }

    fn push_url(_: Account) -> Result<Option<String>, Error> {
        Ok(None)
    }

    fn is_change(_: Account, _: String, _: String) -> bool {
        false
    }
}

export!(Test);
