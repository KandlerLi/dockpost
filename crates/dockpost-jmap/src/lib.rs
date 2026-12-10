//! A sans-IO JMAP client for mail (RFC 8620, RFC 8621).
//!
//! The crate builds request bodies and parses response bodies; the caller does
//! the authenticated HTTP. Fetch the session from `/.well-known/jmap`, parse it
//! with [`Session::parse`], POST [`Request::to_json`] to [`Session::api_url`]
//! and read the results with [`Response::get`].

mod compose;
mod mail;
mod model;
mod request;
mod session;

pub use compose::{Draft, Identity, ReplyHeaders, SUBMISSION, Sent};
pub use mail::{
    ChangesResponse, EMAIL_SUMMARY_PROPERTIES, EmailAddress, EmailBody, EmailBodyPart,
    EmailBodyValue, EmailQuery, EmailSummary, EmailUpdate, GetResponse, Mailbox, QueryResponse,
    SetError, SetResponse, Thread,
};
pub use model::MailAccount;
pub use request::{CallId, Error, Request, Response};
pub use session::{Account, CORE, MAIL, Session};
