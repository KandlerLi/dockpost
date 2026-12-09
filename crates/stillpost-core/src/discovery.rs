use serde::Serialize;
use stillpost_addon::{Discovery, SignIn};
use stillpost_jmap::Session;
use url::Url;

use crate::http::{HttpRequest, Method, Transport};
use crate::{Core, Error, MAX_REDIRECTS, oauth, session_url};

/// A server a provider can serve for an address, and the ways to sign in to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub provider: String,
    pub server: String,
    pub sign_in: Vec<SignIn>,
}

impl<T: Transport> Core<T> {
    /// The servers the installed providers find for `address`: an email address, whose
    /// domain and its usual mail hosts are tried, or a server's own address.
    pub async fn discover(&self, address: &str) -> Result<Vec<Service>, Error> {
        let Some(entry) = &self.jmap.account else {
            return Ok(Vec::new());
        };
        if !entry.discovery.contains(&Discovery::Jmap) {
            return Ok(Vec::new());
        }
        let candidates = match address.trim().rsplit_once('@') {
            Some((_, domain)) => [
                domain.to_owned(),
                format!("mail.{domain}"),
                format!("jmap.{domain}"),
            ]
            .iter()
            .filter_map(|host| session_url(host).ok())
            .collect(),
            None => vec![session_url(address)?],
        };
        for url in candidates {
            if !self.serves_jmap(url.clone()).await {
                continue;
            }
            let mut sign_in = Vec::new();
            if entry.sign_in.contains(&SignIn::Browser) && self.offers_oauth(&url).await {
                sign_in.push(SignIn::Browser);
            }
            if entry.sign_in.contains(&SignIn::Password) {
                sign_in.push(SignIn::Password);
            }
            return Ok(vec![Service {
                provider: self.jmap.id.clone(),
                server: url.to_string(),
                sign_in,
            }]);
        }
        Ok(Vec::new())
    }

    /// Whether a JMAP session answers at `url` before sign-in: it asks for credentials, or
    /// offers an anonymous session. Redirects are followed within the origin only.
    async fn serves_jmap(&self, mut url: Url) -> bool {
        for _ in 0..=MAX_REDIRECTS {
            let request = HttpRequest {
                method: Method::Get,
                url: url.clone(),
                authorization: None,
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
