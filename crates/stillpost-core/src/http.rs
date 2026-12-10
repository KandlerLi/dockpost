//! HTTP on behalf of providers. The core adds credentials; providers never see them.

use std::future::Future;
use std::time::Duration;

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

/// No `Debug`: a form body can carry an authorization code or a refresh token.
pub enum Body {
    Json(String),
    /// `application/x-www-form-urlencoded`, as OAuth token endpoints expect.
    Form(String),
}

/// An outgoing request. No `Debug`: the authorization header is a secret.
pub struct HttpRequest {
    pub method: Method,
    pub url: Url,
    pub authorization: Option<String>,
    pub body: Option<Body>,
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub location: Option<String>,
    pub body: String,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct HttpError(pub String);

/// Sends one request without following redirects; the core decides where credentials may go.
pub trait Transport: Send + Sync + 'static {
    fn send(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, HttpError>> + Send;

    /// Opens a long-lived response, such as an EventSource stream, and hands each
    /// line to `on_line` as it arrives. Returns the HTTP status once the stream ends.
    fn listen(
        &self,
        request: HttpRequest,
        on_line: &mut (dyn FnMut(&str) + Send),
    ) -> impl Future<Output = Result<u16, HttpError>> + Send;
}

pub struct ReqwestTransport {
    client: reqwest::Client,
    /// No overall timeout, only between reads: the server pings well within it.
    stream_client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("Stillpost/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| HttpError(e.to_string()))?;
        let stream_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(180))
            .user_agent(concat!("Stillpost/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| HttpError(e.to_string()))?;
        Ok(Self {
            client,
            stream_client,
        })
    }
}

impl Transport for ReqwestTransport {
    async fn listen(
        &self,
        request: HttpRequest,
        on_line: &mut (dyn FnMut(&str) + Send),
    ) -> Result<u16, HttpError> {
        let mut builder = self
            .stream_client
            .get(request.url)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(authorization) = request.authorization {
            builder = builder.header(reqwest::header::AUTHORIZATION, authorization);
        }
        let mut response = builder.send().await.map_err(|e| HttpError(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Ok(status);
        }
        let mut pending = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| HttpError(e.to_string()))?
        {
            pending.extend_from_slice(&chunk);
            while let Some(end) = pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                on_line(line.trim_end_matches(['\r', '\n']));
            }
        }
        Ok(status)
    }

    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut builder = match request.method {
            Method::Get => self.client.get(request.url),
            Method::Post => self.client.post(request.url),
            Method::Patch => self.client.patch(request.url),
            Method::Delete => self.client.delete(request.url),
        };
        if let Some(authorization) = request.authorization {
            builder = builder.header(reqwest::header::AUTHORIZATION, authorization);
        }
        let (content_type, body) = match request.body {
            Some(Body::Json(body)) => ("application/json", Some(body)),
            Some(Body::Form(body)) => ("application/x-www-form-urlencoded", Some(body)),
            None => ("", None),
        };
        if let Some(body) = body {
            builder = builder
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(body);
        }
        let response = builder.send().await.map_err(|e| HttpError(e.to_string()))?;
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = response
            .text()
            .await
            .map_err(|e| HttpError(e.to_string()))?;
        Ok(HttpResponse {
            status,
            location,
            body,
        })
    }
}

/// Fetches a public file, such as the add-on registry's index or a package, with no
/// credentials. Redirects are followed only to HTTPS; more than `limit` bytes is an error.
pub async fn download(url: &str, limit: usize) -> Result<Vec<u8>, HttpError> {
    let error = |e: reqwest::Error| HttpError(e.to_string());
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 5 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("Stillpost/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(error)?;
    let mut response = client.get(url).send().await.map_err(error)?;
    if !response.status().is_success() {
        return Err(HttpError(format!("{url} answered {}", response.status())));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(error)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > limit {
            return Err(HttpError(format!("{url} is larger than {limit} bytes")));
        }
    }
    Ok(bytes)
}
