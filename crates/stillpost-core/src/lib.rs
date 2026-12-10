//! Core services: accounts, their credentials in the OS keychain, and authenticated HTTP.
//!
//! The app sets the keychain backend with `keyring_core::set_default_store` at
//! startup. Credentials go only to the origin the user signed in to and to the
//! API URL its session names, and only over HTTPS (plain HTTP on loopback is
//! allowed for local development).

mod addons;
mod api;
mod calendar;
mod discovery;
mod error_info;
mod http;
mod oauth;
mod outbox;
pub mod render;
mod secrets;
mod sync;
mod tasks;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use stillpost_cache::Cache;
use stillpost_model::{Account, AccountId, Contract, Mailbox};
use url::{Host, Url};

pub use discovery::{AccountProvider, Service};
pub use error_info::ErrorInfo;
pub use http::{
    Body, HttpError, HttpRequest, HttpResponse, Method, ReqwestTransport, Transport, download,
};
pub use secrets::{Credentials, Secret, cache_key};
pub use sync::SyncReport;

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
    #[error("the server rejected the sign-in")]
    Unauthorized,
    #[error("the server answered with HTTP status {0}")]
    HttpStatus(u16),
    #[error("this account offers nothing Stillpost can use")]
    NothingOffered,
    #[error("there is no provider {0}")]
    UnknownProvider(String),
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
    #[error("the server is unreachable: {0}")]
    Unreachable(String),
    #[error("{0}")]
    NotPermitted(String),
    /// The provider add-on reported a failure.
    #[error("{0}")]
    Provider(String),
    #[error("there is no core function {0}")]
    UnknownMethod(String),
    #[error("invalid parameters for {0}")]
    InvalidParams(String),
    /// An add-on could not be loaded or crashed.
    #[error("add-on error: {0}")]
    Addon(String),
    #[error("accounts still use {0}; remove them first")]
    AddonInUse(String),
    #[error("{0} comes with Stillpost and cannot be replaced or removed")]
    BuiltInAddon(String),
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

pub struct Core<T: Transport> {
    cache: Mutex<Cache>,
    http: Arc<T>,
    /// The installed provider add-ons; the built-in JMAP provider comes first.
    providers: RwLock<Vec<Arc<addons::Provider<T>>>>,
    /// Where provider databases live, and their key; without it they live in memory.
    addon_data: Option<(PathBuf, [u8; 32])>,
    /// Rendered messages by the unguessable token in their URL, newest last.
    pages: Mutex<VecDeque<(String, render::Rendered)>>,
    /// One outbox replay at a time, so nothing is sent or changed twice.
    flushing: tokio::sync::Mutex<()>,
}

impl<T: Transport> Core<T> {
    /// Fails only if the built-in provider add-ons cannot be loaded.
    pub fn new(cache: Cache, http: T) -> Result<Self, Error> {
        Ok(Self {
            cache: Mutex::new(cache),
            http: Arc::new(http),
            providers: RwLock::new(vec![
                Arc::new(addons::Provider::jmap()?),
                Arc::new(addons::Provider::graph()?),
            ]),
            addon_data: None,
            pages: Mutex::default(),
            flushing: tokio::sync::Mutex::default(),
        })
    }

    /// Keeps each provider's own database in `dir`, encrypted with `key`; without this
    /// they live in memory.
    pub fn with_addon_data(mut self, dir: &std::path::Path, key: [u8; 32]) -> Self {
        let providers = self
            .providers
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for provider in providers {
            let provider = Arc::get_mut(provider).expect("no provider is shared before start");
            provider.keep_data_in(dir.join(format!("{}.db", provider.id)), key);
        }
        self.addon_data = Some((dir.to_owned(), key));
        self
    }

    /// Loads a provider add-on from its package, replacing an installed one of the same ID.
    pub fn install_provider(&self, package: &stillpost_addon::Package) -> Result<(), Error> {
        let id = package.manifest.id.as_str();
        let mut provider = addons::Provider::from_package(package)?;
        if let Some((dir, key)) = &self.addon_data {
            provider.keep_data_in(dir.join(format!("{id}.db")), *key);
        }
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if providers.iter().any(|p| p.id == id && p.built_in) {
            return Err(Error::BuiltInAddon(id.to_owned()));
        }
        providers.retain(|p| p.id != id);
        providers.push(Arc::new(provider));
        Ok(())
    }

    /// Forgets an installed add-on: its provider, while no account uses it, its database
    /// and the settings it kept.
    pub fn uninstall_addon(&self, id: &str) -> Result<(), Error> {
        if self.accounts()?.iter().any(|a| a.provider == id) {
            return Err(Error::AddonInUse(id.to_owned()));
        }
        {
            let mut providers = self
                .providers
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if providers.iter().any(|p| p.id == id && p.built_in) {
                return Err(Error::BuiltInAddon(id.to_owned()));
            }
            providers.retain(|p| p.id != id);
        }
        if let Some((dir, _)) = &self.addon_data {
            match std::fs::remove_file(dir.join(format!("{id}.db"))) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(Error::Addon(format!("cannot delete its database: {e}")));
                }
                _ => {}
            }
        }
        self.cache().remove_addon_values(id)?;
        Ok(())
    }

    /// Every installed provider, as of now.
    fn providers(&self) -> Vec<Arc<addons::Provider<T>>> {
        self.providers
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Signs in with a username and an (app) password to `server`, a host name or URL,
    /// which the add-on `provider` serves.
    pub async fn add_account(
        &self,
        provider: &str,
        server: &str,
        username: &str,
        password: Secret,
    ) -> Result<Account, Error> {
        let credentials = Credentials::Basic {
            username: username.trim().to_owned(),
            password,
        };
        self.sign_in(provider, server_url(server)?, credentials)
            .await
    }

    /// Signs in to `server`, which the add-on `provider` serves, with OAuth in the system
    /// browser; `open` shows the authorization URL there. The browser returns to a loopback
    /// address on this device.
    pub async fn add_account_with_oauth(
        &self,
        provider: &str,
        server: &str,
        oauth: &OAuthProvider,
        open: impl FnOnce(&Url) -> Result<(), String>,
    ) -> Result<Account, Error> {
        let signed_at = server_url(server)?;
        let loopback = oauth::Loopback::bind().await?;
        let entry = self.provider(provider)?;
        let fixed = entry.account.as_ref().and_then(|a| a.oauth.as_ref());
        let (metadata, client_id) = match fixed {
            Some(entry) => (oauth::Metadata::fixed(entry)?, entry.client_id.clone()),
            None => {
                self.identity_provider(server, &signed_at, oauth, &loopback)
                    .await?
            }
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
            &*self.http,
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
        self.sign_in(provider, signed_at, credentials).await
    }

    /// The identity provider the user named, or the server's own, and a client ID there:
    /// the one given, or one registered for Stillpost.
    async fn identity_provider(
        &self,
        server: &str,
        signed_at: &Url,
        oauth: &OAuthProvider,
        loopback: &oauth::Loopback,
    ) -> Result<(oauth::Metadata, String), Error> {
        let issuer = match oauth.issuer.as_deref().map(str::trim) {
            Some(issuer) if !issuer.is_empty() => {
                let url =
                    Url::parse(issuer).map_err(|_| Error::InvalidServer(issuer.to_owned()))?;
                ensure_secure(&url)?;
                url
            }
            _ => Url::parse(&signed_at.origin().ascii_serialization())
                .map_err(|_| Error::InvalidServer(server.to_owned()))?,
        };
        let metadata = oauth::discover(&*self.http, &issuer).await?;
        let client_id = match oauth.client_id.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => match &metadata.registration_endpoint {
                Some(endpoint) => {
                    oauth::register(&*self.http, endpoint, &loopback.redirect_uri).await?
                }
                None => return Err(Error::OAuthUnsupported(issuer.to_string())),
            },
        };
        Ok((metadata, client_id))
    }

    /// Lets the provider check fresh credentials, then stores the account. Signing in
    /// again to the same account keeps its ID.
    async fn sign_in(
        &self,
        provider: &str,
        signed_at: Url,
        credentials: Credentials,
    ) -> Result<Account, Error> {
        let provider = self.provider(provider)?;
        let signed = provider
            .sign_in(self.http.clone(), &signed_at, credentials.clone())
            .await?;
        let server =
            Url::parse(&signed.server).map_err(|_| Error::InvalidServer(signed.server.clone()))?;
        if server.origin() != signed_at.origin() {
            return Err(Error::CrossOriginRedirect(signed.server));
        }
        if signed.contracts.is_empty() {
            return Err(Error::NothingOffered);
        }
        let same = |a: &Account| {
            a.provider == provider.id
                && a.remote_id == signed.remote_id
                && Url::parse(&a.server).is_ok_and(|s| s.origin() == server.origin())
        };
        let id = match self.accounts()?.into_iter().find(same) {
            Some(existing) => existing.id,
            None => AccountId(format!(
                "{}:{}:{}",
                provider.id,
                server.origin().ascii_serialization(),
                signed.remote_id
            )),
        };
        let account = Account {
            id,
            provider: provider.id.clone(),
            remote_id: signed.remote_id,
            name: signed.name,
            server: server.to_string(),
            contracts: signed
                .contracts
                .into_iter()
                .map(|name| Contract {
                    name,
                    enabled: true,
                })
                .collect(),
        };

        secrets::store(&account.id, &credentials)?;
        if let Err(error) = self.cache().upsert_account(&account) {
            let _ = secrets::delete(&account.id);
            return Err(error.into());
        }
        Ok(account)
    }

    /// Switches one of the contracts an account offers on or off.
    pub fn set_contract(&self, id: &AccountId, contract: &str, enabled: bool) -> Result<(), Error> {
        let account = self.account(id)?;
        if self.cache().set_contract(&account.id, contract, enabled)? {
            Ok(())
        } else {
            Err(Error::InvalidParams(format!("{contract} for {}", id.0)))
        }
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
            oauth::revoke(&*self.http, &endpoint, &client_id, &token).await;
        }
        secrets::delete(id)?;
        self.cache().remove_account(id)?;
        Ok(())
    }

    /// The cached mailboxes of an account, as of its last sync.
    pub fn mailboxes(&self, id: &AccountId) -> Result<Vec<Mailbox>, Error> {
        Ok(self.cache().mailboxes(id)?)
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn provider(&self, id: &str) -> Result<Arc<addons::Provider<T>>, Error> {
        self.providers()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| Error::UnknownProvider(id.to_owned()))
    }

    #[cfg(test)]
    fn install(&mut self, provider: addons::Provider<T>) {
        self.providers.get_mut().unwrap().push(Arc::new(provider));
    }

    fn account(&self, id: &AccountId) -> Result<Account, Error> {
        self.accounts()?
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| Error::UnknownAccount(id.0.clone()))
    }
}

/// The stored credentials, refreshed first when they are about to expire or `force` is set.
async fn credentials<T: Transport>(
    http: &T,
    id: &AccountId,
    force: bool,
) -> Result<Credentials, Error> {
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
    let endpoint =
        Url::parse(&token_endpoint).map_err(|_| Error::InvalidServer(token_endpoint.clone()))?;
    let tokens = oauth::refresh(http, &endpoint, &client_id, &refresh_token).await?;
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

/// A server the user typed: a host name or a URL, HTTPS unless on loopback.
fn server_url(server: &str) -> Result<Url, Error> {
    let server = server.trim();
    let invalid = || Error::InvalidServer(server.to_owned());
    let url = if server.contains("://") {
        Url::parse(server)
    } else {
        Url::parse(&format!("https://{server}"))
    }
    .map_err(|_| invalid())?;
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    ensure_secure(&url)?;
    Ok(url)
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
