//! A provider for the add-on host's tests: the account's remote id picks how it
//! misbehaves (`loop`, `allocate`); any other id syncs nothing, successfully. Signing in
//! offers `org.example.tickets`, a contract that is not mail.

wit_bindgen::generate!({ world: "provider", path: "../../wit" });

use exports::stillpost::mail::account::{self, SignedIn};
use exports::stillpost::mail::store::{self, Account, Changes, Error, States};
use stillpost::mail::http;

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
