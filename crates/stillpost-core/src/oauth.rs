//! OAuth 2.0 sign-in for native apps: authorization code with PKCE in the
//! system browser and a loopback redirect (RFC 6749, 7636, 8252), server
//! metadata discovery (RFC 8414, OpenID Connect) and dynamic client
//! registration (RFC 7591).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::http::{Body, HttpRequest, Method, Transport};
use crate::{Error, Secret, ensure_secure};

/// Scopes requested when the server lists them: OpenID identity for servers that
/// validate tokens through an identity provider, `offline_access` for a refresh token.
const WANTED_SCOPES: &[&str] = &["openid", "email", "profile", "offline_access"];

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Metadata {
    pub authorization_endpoint: Url,
    pub token_endpoint: Url,
    pub registration_endpoint: Option<Url>,
    pub revocation_endpoint: Option<Url>,
    pub scopes_supported: Option<Vec<String>>,
    /// The scopes a provider's manifest asks for, instead of the wanted ones.
    #[serde(skip)]
    pub requested_scope: Option<String>,
}

impl Metadata {
    /// The endpoints and scopes a provider's manifest names for its identity provider.
    pub fn fixed(oauth: &stillpost_addon::OAuthEntry) -> Result<Self, Error> {
        let url = |endpoint: &str| {
            let url =
                Url::parse(endpoint).map_err(|_| Error::InvalidServer(endpoint.to_owned()))?;
            ensure_secure(&url)?;
            Ok::<_, Error>(url)
        };
        Ok(Self {
            authorization_endpoint: url(&oauth.authorization_endpoint)?,
            token_endpoint: url(&oauth.token_endpoint)?,
            registration_endpoint: None,
            revocation_endpoint: None,
            scopes_supported: None,
            requested_scope: (!oauth.scopes.is_empty()).then(|| oauth.scopes.join(" ")),
        })
    }

    pub fn scope(&self) -> Option<String> {
        if let Some(scope) = &self.requested_scope {
            return Some(scope.clone());
        }
        let supported = self.scopes_supported.as_ref()?;
        let scopes: Vec<&str> = WANTED_SCOPES
            .iter()
            .copied()
            .filter(|wanted| supported.iter().any(|s| s == wanted))
            .collect();
        (!scopes.is_empty()).then(|| scopes.join(" "))
    }
}

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
    pub expires_in: Option<u64>,
}

impl TokenResponse {
    pub fn expires_at(&self) -> Option<u64> {
        self.expires_in.map(|seconds| now() + seconds)
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Reads the authorization server metadata, trying RFC 8414 first, then OpenID Connect.
pub(crate) async fn discover(http: &impl Transport, issuer: &Url) -> Result<Metadata, Error> {
    let base = issuer.as_str().trim_end_matches('/');
    let path = issuer.path().trim_end_matches('/');
    let origin = issuer.origin().ascii_serialization();
    let candidates = [
        format!("{origin}/.well-known/oauth-authorization-server{path}"),
        format!("{base}/.well-known/openid-configuration"),
    ];
    for candidate in candidates {
        let url = Url::parse(&candidate).map_err(|_| Error::InvalidServer(candidate.clone()))?;
        let response = http
            .send(HttpRequest {
                method: Method::Get,
                url,
                authorization: None,
                headers: Vec::new(),
                body: None,
            })
            .await?;
        if response.status == 200 {
            let metadata: Metadata = serde_json::from_str(&response.body)
                .map_err(|e| Error::OAuth(format!("unreadable server metadata: {e}")))?;
            ensure_secure(&metadata.authorization_endpoint)?;
            ensure_secure(&metadata.token_endpoint)?;
            return Ok(metadata);
        }
    }
    Err(Error::OAuthUnsupported(issuer.to_string()))
}

/// Registers Stillpost as a public client and returns its client ID.
pub(crate) async fn register(
    http: &impl Transport,
    endpoint: &Url,
    redirect_uri: &Url,
) -> Result<String, Error> {
    ensure_secure(endpoint)?;
    let body = serde_json::json!({
        "client_name": "Stillpost",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
    });
    let response = http
        .send(HttpRequest {
            method: Method::Post,
            url: endpoint.clone(),
            authorization: None,
            headers: Vec::new(),
            body: Some(Body::Json(body.to_string())),
        })
        .await?;
    #[derive(Deserialize)]
    struct Registered {
        client_id: String,
    }
    match response.status {
        200 | 201 => serde_json::from_str::<Registered>(&response.body)
            .map(|r| r.client_id)
            .map_err(|e| Error::OAuth(format!("unreadable client registration: {e}"))),
        status => Err(Error::OAuth(format!(
            "client registration failed with HTTP status {status}"
        ))),
    }
}

pub(crate) struct Pkce {
    pub verifier: Secret,
    pub challenge: String,
}

pub(crate) fn pkce() -> Result<Pkce, Error> {
    let verifier = random_token()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok(Pkce {
        verifier: Secret::new(verifier),
        challenge,
    })
}

pub(crate) fn random_token() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::OAuth(format!("no randomness: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) struct AuthorizationRequest<'a> {
    pub metadata: &'a Metadata,
    pub client_id: &'a str,
    pub redirect_uri: &'a Url,
    pub state: &'a str,
    pub challenge: &'a str,
}

impl AuthorizationRequest<'_> {
    pub fn url(&self) -> Url {
        let mut url = self.metadata.authorization_endpoint.clone();
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("response_type", "code")
                .append_pair("client_id", self.client_id)
                .append_pair("redirect_uri", self.redirect_uri.as_str())
                .append_pair("state", self.state)
                .append_pair("code_challenge", self.challenge)
                .append_pair("code_challenge_method", "S256");
            if let Some(scope) = self.metadata.scope() {
                query.append_pair("scope", &scope);
            }
        }
        url
    }
}

/// The local end of the browser redirect, on a random port of 127.0.0.1.
pub(crate) struct Loopback {
    listener: TcpListener,
    pub redirect_uri: Url,
}

impl Loopback {
    pub async fn bind() -> Result<Self, Error> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| Error::OAuth(format!("cannot listen for the sign-in: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| Error::OAuth(e.to_string()))?
            .port();
        let redirect_uri = Url::parse(&format!("http://127.0.0.1:{port}/callback"))
            .expect("a loopback URL always parses");
        Ok(Self {
            listener,
            redirect_uri,
        })
    }

    /// Waits for the browser to return with an authorization code for `state`.
    pub async fn code(self, state: &str) -> Result<Secret, Error> {
        tokio::time::timeout(SIGN_IN_TIMEOUT, self.accept(state))
            .await
            .map_err(|_| Error::OAuth("the sign-in in the browser timed out".to_owned()))?
    }

    async fn accept(self, state: &str) -> Result<Secret, Error> {
        loop {
            let (mut stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| Error::OAuth(e.to_string()))?;
            let mut buffer = vec![0u8; 8192];
            let mut read = 0;
            while read < buffer.len() {
                let n = stream.read(&mut buffer[read..]).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                read += n;
                if buffer[..read].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&buffer[..read]);
            let target = request
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("GET "))
                .and_then(|rest| rest.split(' ').next())
                .unwrap_or("");
            let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
                continue;
            };
            if url.path() != "/callback" {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                    .await;
                continue;
            }
            let result = callback_result(&url, state);
            let message = match &result {
                Ok(_) => "Signed in. You can close this tab and return to Stillpost.",
                Err(_) => "The sign-in did not complete. Return to Stillpost for details.",
            };
            let page = format!(
                "<!doctype html><meta charset=utf-8><title>Stillpost</title>\
                 <p style=\"font:16px system-ui;margin:40px\">{message}</p>"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
            return result;
        }
    }
}

fn callback_result(url: &Url, state: &str) -> Result<Secret, Error> {
    let param = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if param("state").as_deref() != Some(state) {
        return Err(Error::OAuth(
            "the browser returned an unexpected sign-in".to_owned(),
        ));
    }
    if let Some(error) = param("error") {
        return Err(Error::OAuth(format!(
            "the server refused the sign-in: {error}"
        )));
    }
    param("code")
        .map(Secret::new)
        .ok_or_else(|| Error::OAuth("the browser returned no authorization code".to_owned()))
}

pub(crate) async fn exchange_code(
    http: &impl Transport,
    token_endpoint: &Url,
    client_id: &str,
    code: &Secret,
    verifier: &Secret,
    redirect_uri: &Url,
) -> Result<TokenResponse, Error> {
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", code.expose())
        .append_pair("redirect_uri", redirect_uri.as_str())
        .append_pair("client_id", client_id)
        .append_pair("code_verifier", verifier.expose())
        .finish();
    token_request(http, token_endpoint, form).await
}

pub(crate) async fn refresh(
    http: &impl Transport,
    token_endpoint: &Url,
    client_id: &str,
    refresh_token: &Secret,
) -> Result<TokenResponse, Error> {
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("refresh_token", refresh_token.expose())
        .append_pair("client_id", client_id)
        .finish();
    token_request(http, token_endpoint, form).await
}

/// Best effort (RFC 7009): the account is removed locally whatever the server answers.
pub(crate) async fn revoke(http: &impl Transport, endpoint: &Url, client_id: &str, token: &Secret) {
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token.expose())
        .append_pair("client_id", client_id)
        .finish();
    let _ = http
        .send(HttpRequest {
            method: Method::Post,
            url: endpoint.clone(),
            authorization: None,
            headers: Vec::new(),
            body: Some(Body::Form(form)),
        })
        .await;
}

async fn token_request(
    http: &impl Transport,
    token_endpoint: &Url,
    form: String,
) -> Result<TokenResponse, Error> {
    let response = http
        .send(HttpRequest {
            method: Method::Post,
            url: token_endpoint.clone(),
            authorization: None,
            headers: Vec::new(),
            body: Some(Body::Form(form)),
        })
        .await?;
    match response.status {
        200 => serde_json::from_str(&response.body)
            .map_err(|_| Error::OAuth("unreadable token response".to_owned())),
        400 | 401 => Err(Error::Unauthorized),
        status => Err(Error::OAuth(format!(
            "the token endpoint answered with HTTP status {status}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_the_s256_challenge_from_the_verifier() {
        // The example from RFC 7636, appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let generated = pkce().unwrap();
        assert_eq!(generated.verifier.expose().len(), 43);
        assert_ne!(pkce().unwrap().verifier, generated.verifier);
    }

    #[test]
    fn requests_only_scopes_the_server_lists() {
        let metadata = |scopes: Option<&[&str]>| Metadata {
            authorization_endpoint: Url::parse("https://id.example.com/authorize").unwrap(),
            token_endpoint: Url::parse("https://id.example.com/token").unwrap(),
            registration_endpoint: None,
            revocation_endpoint: None,
            scopes_supported: scopes.map(|s| s.iter().map(|s| s.to_string()).collect()),
            requested_scope: None,
        };

        assert_eq!(
            metadata(Some(&["openid", "groups", "offline_access"])).scope(),
            Some("openid offline_access".to_owned())
        );
        assert_eq!(metadata(None).scope(), None);
    }

    #[tokio::test]
    async fn receives_the_code_on_the_loopback_redirect() {
        let loopback = Loopback::bind().await.unwrap();
        let port = loopback.redirect_uri.port().unwrap();
        let browser = tokio::spawn(async move {
            let mut favicon = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            favicon
                .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            stream
                .write_all(b"GET /callback?code=abc&state=s1 HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let mut page = String::new();
            stream.read_to_string(&mut page).await.unwrap();
            page
        });

        let code = loopback.code("s1").await.unwrap();

        assert_eq!(code.expose(), "abc");
        assert!(browser.await.unwrap().contains("Signed in"));
    }

    #[test]
    fn rejects_a_callback_with_the_wrong_state_or_an_error() {
        let url = |query: &str| Url::parse(&format!("http://127.0.0.1/callback?{query}")).unwrap();

        assert!(callback_result(&url("code=abc&state=other"), "s1").is_err());
        assert!(callback_result(&url("error=access_denied&state=s1"), "s1").is_err());
        assert_eq!(
            callback_result(&url("code=abc&state=s1"), "s1")
                .unwrap()
                .expose(),
            "abc"
        );
    }
}
