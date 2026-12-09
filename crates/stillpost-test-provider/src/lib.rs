//! A provider for the add-on host's tests: the account's remote id picks how it
//! misbehaves (`loop`, `allocate`); any other id syncs nothing, successfully.

wit_bindgen::generate!({ world: "provider", path: "../../wit" });

use exports::stillpost::mail::store::{self, Account, Changes, Error, States};

struct Test;

impl store::Guest for Test {
    fn sync(account: Account, states: States) -> Result<Changes, Error> {
        match account.remote_id.as_str() {
            "loop" => loop {
                std::hint::black_box(());
            },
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
