use serde::Serialize;
use stillpost_addon::{Discovery, SignIn};
use stillpost_jmap::Session;
use url::Url;

use crate::http::{HttpRequest, Method, Transport};
use crate::{Core, Error, MAX_REDIRECTS, oauth, server_url};

/// A server a provider can serve for an address, and the ways to sign in to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub provider: String,
    pub server: String,
    pub sign_in: Vec<SignIn>,
    /// Browser sign-in may need an identity provider from the user: the provider names none.
    pub ask_identity_provider: bool,
}

/// An installed provider that accounts can be set up with, and its sign-in flows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProvider {
    pub id: String,
    pub sign_in: Vec<SignIn>,
    pub ask_identity_provider: bool,
}

impl<T: Transport> Core<T> {
    /// The providers to pick from when discovery finds nothing.
    pub fn account_providers(&self) -> Vec<AccountProvider> {
        self.providers()
            .iter()
            .filter_map(|p| {
                let entry = p.account.as_ref()?;
                Some(AccountProvider {
                    id: p.id.clone(),
                    sign_in: entry.sign_in.clone(),
                    ask_identity_provider: entry.oauth.is_none(),
                })
            })
            .collect()
    }

    /// The servers the installed providers find for `address`: an email address, whose
    /// domain and its usual mail hosts are tried, or a server's own address.
    pub async fn discover(&self, address: &str) -> Result<Vec<Service>, Error> {
        let known = self.known_domain(address);
        if !known.is_empty() {
            return Ok(known);
        }
        let providers = self.providers();
        let jmap: Vec<_> = providers
            .iter()
            .filter_map(|p| Some((p, p.account.as_ref()?)))
            .filter(|(_, entry)| entry.discovery.contains(&Discovery::Jmap))
            .collect();
        if jmap.is_empty() {
            return Ok(Vec::new());
        }
        let candidates = match address.trim().rsplit_once('@') {
            Some((_, domain)) => [
                domain.to_owned(),
                format!("mail.{domain}"),
                format!("jmap.{domain}"),
            ]
            .iter()
            .filter_map(|host| jmap_url(host).ok())
            .collect(),
            None => vec![jmap_url(address)?],
        };
        for url in candidates {
            if !self.serves_jmap(url.clone()).await {
                continue;
            }
            let browser = self.offers_oauth(&url).await;
            return Ok(jmap
                .iter()
                .map(|(provider, entry)| Service {
                    provider: provider.id.clone(),
                    server: url.to_string(),
                    sign_in: entry
                        .sign_in
                        .iter()
                        .copied()
                        .filter(|flow| *flow != SignIn::Browser || browser)
                        .collect(),
                    ask_identity_provider: entry.oauth.is_none(),
                })
                .collect());
        }
        Ok(Vec::new())
    }

    /// The providers that name the address's domain, at the server they name with it.
    fn known_domain(&self, address: &str) -> Vec<Service> {
        let Some((_, domain)) = address.trim().rsplit_once('@') else {
            return Vec::new();
        };
        self.providers()
            .iter()
            .filter_map(|p| Some((p, p.account.as_ref()?)))
            .filter(|(_, entry)| entry.discovery.contains(&Discovery::Domains))
            .filter(|(_, entry)| entry.domains.iter().any(|d| d.eq_ignore_ascii_case(domain)))
            .filter_map(|(provider, entry)| {
                Some(Service {
                    provider: provider.id.clone(),
                    server: entry.server.clone()?,
                    sign_in: entry.sign_in.clone(),
                    ask_identity_provider: entry.oauth.is_none(),
                })
            })
            .collect()
    }

    /// Whether a JMAP session answers at `url` before sign-in: it asks for credentials, or
    /// offers an anonymous session. Redirects are followed within the origin only.
    async fn serves_jmap(&self, mut url: Url) -> bool {
        for _ in 0..=MAX_REDIRECTS {
            let request = HttpRequest {
                method: Method::Get,
                url: url.clone(),
                authorization: None,
                headers: Vec::new(),
                body: None,
            };
            let Ok(response) = self.http.send(request).await else {
                return false;
            };
            match response.status {
                401 => return true,
                200 => return Session::parse(&response.body).is_ok(),
                301 | 302 | 303 | 307 | 308 => {
                    match response.location.and_then(|l| url.join(&l).ok()) {
                        Some(next) if next.origin() == url.origin() => url = next,
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    async fn offers_oauth(&self, server: &Url) -> bool {
        match Url::parse(&server.origin().ascii_serialization()) {
            Ok(origin) => oauth::discover(&*self.http, &origin).await.is_ok(),
            Err(_) => false,
        }
    }
}

/// Where a JMAP server publishes its session (RFC 8620, section 2.2).
fn jmap_url(server: &str) -> Result<Url, Error> {
    let mut url = server_url(server)?;
    if url.path() == "/" {
        url.set_path("/.well-known/jmap");
    }
    Ok(url)
}
