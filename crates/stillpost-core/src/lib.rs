//! Core services: accounts, their credentials in the OS keychain, and authenticated HTTP.
//!
//! The app sets the keychain backend with `keyring_core::set_default_store` at
//! startup. Credentials go only to the origin the user signed in to and to the
//! API URL its session names, and only over HTTPS (plain HTTP on loopback is
//! allowed for local development).

mod http;
mod oauth;
mod secrets;

use std::sync::{Mutex, MutexGuard, PoisonError};

use stillpost_cache::Cache;
use stillpost_jmap::{GetResponse, Request, Response, Session};
use stillpost_model::{Account, AccountId, Mailbox};
use url::{Host, Url};

pub use http::{Body, HttpError, HttpRequest, HttpResponse, Method, ReqwestTransport, Transport};
pub use secrets::{Credentials, Secret};

const MAX_REDIRECTS: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0:?} is not a valid server address")]
    InvalidServer(String),
    #[error("{0} is not encrypted; use an https:// address")]
    InsecureServer(String),
    #[error(
        "the server sent the sign-in to another address ({0}), probably a login page in front \
         of it; enter the mail server's own address instead"
    )]
    CrossOriginRedirect(String),
    #[error("the server redirected too many times")]
    TooManyRedirects,
    #[error("the server rejected the sign-in")]
    Unauthorized,
    #[error("the server answered with HTTP status {0}")]
    HttpStatus(u16),
    #[error("this account offers no mail")]
    NoMailAccount,
    #[error("there is no account {0}")]
    UnknownAccount(String),
    #[error("the keychain has no credentials for this account; sign in again")]
    MissingCredentials,
    #[error("{0} offers no OAuth sign-in; use an app password or name an identity provider")]
    OAuthUnsupported(String),
    #[error("OAuth sign-in failed: {0}")]
    OAuth(String),
    #[error("network error: {0}")]
    Http(#[from] HttpError),
    /// Only the message: some keychain errors carry the stored secret in their fields.
    #[error("keychain error: {0}")]
    Keychain(String),
    #[error("cache error: {0}")]
    Cache(#[from] stillpost_cache::Error),
    #[error("unexpected server response: {0}")]
    Jmap(#[from] stillpost_jmap::Error),
}

impl From<keyring_core::Error> for Error {
    fn from(error: keyring_core::Error) -> Self {
        Self::Keychain(error.to_string())
    }
}

/// Where to sign in with OAuth. By default the mail server's own authorization
/// server, with a client registered on the fly; an identity provider in front of
/// the server (such as the one its accounts come from) needs its issuer URL and
/// a client ID registered there for Stillpost.
#[derive(Debug, Clone, Default)]
pub struct OAuthProvider {
    pub issuer: Option<String>,
    pub client_id: Option<String>,
}

pub struct Core<T> {
    cache: Mutex<Cache>,
    http: T,
}

impl<T: Transport> Core<T> {
    pub fn new(cache: Cache, http: T) -> Self {
        Self {
            cache: Mutex::new(cache),
            http,
        }
    }

    /// Signs in to a JMAP server with a username and an (app) password.
    /// `server` is a host name, a base URL or the session URL itself.
    pub async fn add_jmap_account(
        &self,
        server: &str,
        username: &str,
        password: Secret,
    ) -> Result<Account, Error> {
        let credentials = Credentials::Basic {
            username: username.trim().to_owned(),
            password,
        };
        self.sign_in(session_url(server)?, credentials).await
    }

    /// Signs in to a JMAP server with OAuth in the system browser; `open` shows the
    /// authorization URL there. The browser returns to a loopback address on this device.
    pub async fn add_jmap_account_with_oauth(
        &self,
        server: &str,
        provider: &OAuthProvider,
        open: impl FnOnce(&Url) -> Result<(), String>,
    ) -> Result<Account, Error> {
        let session = session_url(server)?;
        let issuer = match provider.issuer.as_deref().map(str::trim) {
            Some(issuer) if !issuer.is_empty() => {
                let url =
                    Url::parse(issuer).map_err(|_| Error::InvalidServer(issuer.to_owned()))?;
                ensure_secure(&url)?;
                url
            }
            _ => Url::parse(&session.origin().ascii_serialization())
                .map_err(|_| Error::InvalidServer(server.to_owned()))?,
        };
        let metadata = oauth::discover(&self.http, &issuer).await?;
        let loopback = oauth::Loopback::bind().await?;
        let client_id = match provider.client_id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => match &metadata.registration_endpoint {
                Some(endpoint) => {
                    oauth::register(&self.http, endpoint, &loopback.redirect_uri).await?
                }
                None => return Err(Error::OAuthUnsupported(issuer.to_string())),
            },
        };

        let pkce = oauth::pkce()?;
        let state = oauth::random_token()?;
        let authorization = oauth::AuthorizationRequest {
            metadata: &metadata,
            client_id: &client_id,
            redirect_uri: &loopback.redirect_uri,
            state: &state,
            challenge: &pkce.challenge,
        };
        open(&authorization.url()).map_err(Error::OAuth)?;
        let redirect_uri = loopback.redirect_uri.clone();
        let code = loopback.code(&state).await?;
        let tokens = oauth::exchange_code(
            &self.http,
            &metadata.token_endpoint,
            &client_id,
            &code,
            &pkce.verifier,
            &redirect_uri,
        )
        .await?;

        let credentials = Credentials::OAuth {
            client_id,
            token_endpoint: metadata.token_endpoint.to_string(),
            revocation_endpoint: metadata.revocation_endpoint.map(|u| u.to_string()),
            expires_at: tokens.expires_at(),
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
        };
        self.sign_in(session, credentials).await
    }

    /// Fetches the session with fresh credentials and stores the account.
    async fn sign_in(&self, session_url: Url, credentials: Credentials) -> Result<Account, Error> {
        let (url, session) = self.fetch_session(session_url, &credentials).await?;
        ensure_secure(&api_url(&session)?)?;
        let remote_id = session.primary_mail_account().ok_or(Error::NoMailAccount)?;
        let id = AccountId(format!(
            "jmap:{}:{remote_id}",
            url.origin().ascii_serialization()
        ));
        let account = session
            .mail_account(id, url.as_str())
            .ok_or(Error::NoMailAccount)?;

        secrets::store(&account.id, &credentials)?;
        if let Err(error) = self.cache().upsert_account(&account) {
            let _ = secrets::delete(&account.id);
            return Err(error.into());
        }
        Ok(account)
    }

    pub fn accounts(&self) -> Result<Vec<Account>, Error> {
        Ok(self.cache().accounts()?)
    }

    /// Revokes OAuth tokens where the server supports it, removes the credentials from
    /// the keychain, then everything cached for the account.
    pub async fn remove_account(&self, id: &AccountId) -> Result<(), Error> {
        if let Ok(Credentials::OAuth {
            client_id,
            revocation_endpoint: Some(endpoint),
            access_token,
            refresh_token,
            ..
        }) = secrets::load(id)
            && let Ok(endpoint) = Url::parse(&endpoint)
        {
            let token = refresh_token.unwrap_or(access_token);
            oauth::revoke(&self.http, &endpoint, &client_id, &token).await;
        }
        secrets::delete(id)?;
        self.cache().remove_account(id)?;
        Ok(())
    }

    /// Fetches all mailboxes of an account and replaces the cached ones.
    pub async fn refresh_mailboxes(&self, id: &AccountId) -> Result<Vec<Mailbox>, Error> {
        let account = self.account(id)?;
        let credentials = self.credentials(id, false).await?;
        match self.fetch_mailboxes(&account, &credentials).await {
            Err(Error::Unauthorized) if matches!(credentials, Credentials::OAuth { .. }) => {
                let credentials = self.credentials(id, true).await?;
                self.fetch_mailboxes(&account, &credentials).await
            }
            result => result,
        }
    }

    async fn fetch_mailboxes(
        &self,
        account: &Account,
        credentials: &Credentials,
    ) -> Result<Vec<Mailbox>, Error> {
        let id = &account.id;
        let url = Url::parse(&account.server)
            .map_err(|_| Error::InvalidServer(account.server.clone()))?;
        let (_, session) = self.fetch_session(url, credentials).await?;
        let api = api_url(&session)?;
        ensure_secure(&api)?;

        let mut request = Request::new();
        let call = request.mailbox_get(&account.remote_id);
        let body = self.post(api, credentials, request.to_json()).await?;
        let result: GetResponse<stillpost_jmap::Mailbox> = Response::parse(&body)?.get(&call)?;
        let mailboxes: Vec<Mailbox> = result.list.into_iter().map(|m| m.into_model(id)).collect();

        let mut cache = self.cache();
        let gone: Vec<String> = cache
            .mailboxes(id)?
            .into_iter()
            .map(|m| m.remote_id)
            .filter(|cached| !mailboxes.iter().any(|m| &m.remote_id == cached))
            .collect();
        cache.remove_mailboxes(id, &gone)?;
        cache.upsert_mailboxes(&mailboxes)?;
        cache.set_sync_state(id, "Mailbox", &result.state)?;
        Ok(mailboxes)
    }

    /// The stored credentials, refreshed first when they are about to expire or `force` is set.
    async fn credentials(&self, id: &AccountId, force: bool) -> Result<Credentials, Error> {
        let credentials = secrets::load(id)?;
        if !(force || credentials.expiring(oauth::now())) {
            return Ok(credentials);
        }
        let Credentials::OAuth {
            client_id,
            token_endpoint,
            revocation_endpoint,
            refresh_token: Some(refresh_token),
            ..
        } = credentials
        else {
            return Ok(credentials);
        };
        let endpoint = Url::parse(&token_endpoint)
            .map_err(|_| Error::InvalidServer(token_endpoint.clone()))?;
        let tokens = oauth::refresh(&self.http, &endpoint, &client_id, &refresh_token).await?;
        let refreshed = Credentials::OAuth {
            client_id,
            token_endpoint,
            revocation_endpoint,
            expires_at: tokens.expires_at(),
            access_token: tokens.access_token,
            // Servers that rotate refresh tokens send a new one; others keep the old one valid.
            refresh_token: Some(tokens.refresh_token.unwrap_or(refresh_token)),
        };
        secrets::store(id, &refreshed)?;
        Ok(refreshed)
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn account(&self, id: &AccountId) -> Result<Account, Error> {
        self.accounts()?
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| Error::UnknownAccount(id.0.clone()))
    }

    /// Follows redirects within the same origin only, so credentials never leave it.
    async fn fetch_session(
        &self,
        mut url: Url,
        credentials: &Credentials,
    ) -> Result<(Url, Session), Error> {
        for _ in 0..=MAX_REDIRECTS {
            let response = self
                .http
                .send(HttpRequest {
                    method: Method::Get,
                    url: url.clone(),
                    authorization: Some(credentials.authorization()),
                    body: None,
                })
                .await?;
            match response.status {
                200 => {
                    let session = Session::parse(&response.body)?;
                    // Some servers answer rejected credentials with an anonymous session.
                    if session.username.is_empty() {
                        return Err(Error::Unauthorized);
                    }
                    return Ok((url, session));
                }
                301 | 302 | 303 | 307 | 308 => {
                    let next = response
                        .location
                        .as_deref()
                        .and_then(|location| url.join(location).ok())
                        .ok_or(Error::HttpStatus(response.status))?;
                    if next.origin() != url.origin() {
                        return Err(Error::CrossOriginRedirect(next.to_string()));
                    }
                    url = next;
                }
                401 | 403 => return Err(Error::Unauthorized),
                status => return Err(Error::HttpStatus(status)),
            }
        }
        Err(Error::TooManyRedirects)
    }

    async fn post(
        &self,
        url: Url,
        credentials: &Credentials,
        body: String,
    ) -> Result<String, Error> {
        let response = self
            .http
            .send(HttpRequest {
                method: Method::Post,
                url,
                authorization: Some(credentials.authorization()),
                body: Some(Body::Json(body)),
            })
            .await?;
        match response.status {
            200 => Ok(response.body),
            401 | 403 => Err(Error::Unauthorized),
            status => Err(Error::HttpStatus(status)),
        }
    }
}

fn session_url(server: &str) -> Result<Url, Error> {
    let server = server.trim();
    let invalid = || Error::InvalidServer(server.to_owned());
    let mut url = if server.contains("://") {
        Url::parse(server)
    } else {
        Url::parse(&format!("https://{server}"))
    }
    .map_err(|_| invalid())?;
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    ensure_secure(&url)?;
    if url.path() == "/" {
        url.set_path("/.well-known/jmap");
    }
    Ok(url)
}

fn api_url(session: &Session) -> Result<Url, Error> {
    Url::parse(&session.api_url).map_err(|_| Error::InvalidServer(session.api_url.clone()))
}

fn ensure_secure(url: &Url) -> Result<(), Error> {
    let loopback = match url.host() {
        Some(Host::Domain(domain)) => domain == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    match url.scheme() {
        "https" => Ok(()),
        "http" if loopback => Ok(()),
        _ => Err(Error::InsecureServer(url.to_string())),
    }
}

#[cfg(test)]
mod tests;
