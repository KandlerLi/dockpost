//! The built-in add-ons' views: their manifests, and the `stillpost-addon:` scheme
//! that serves their files to sandboxed iframes, each under its own CSP.

use std::borrow::Cow;

use serde::Serialize;
use stillpost_addon::Manifest;
use tauri::http::{Request, Response, StatusCode, header};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/addons.rs"));
}

pub const SCHEME: &str = "stillpost-addon";

/// How the webview spells the scheme's origin: Windows and Android serve custom
/// schemes over `http://<scheme>.localhost`.
#[cfg(any(windows, target_os = "android"))]
const ORIGIN: &str = "http://stillpost-addon.localhost";
#[cfg(not(any(windows, target_os = "android")))]
const ORIGIN: &str = "stillpost-addon://localhost";

/// The shell's own origins, in development and in the built app, which may embed views.
const SHELL: &str = "http://localhost:1420 tauri://localhost http://tauri.localhost";

#[derive(Debug, Clone, Serialize)]
pub struct AddonView {
    id: String,
    title: String,
    slot: Option<String>,
    url: String,
    permissions: Vec<&'static str>,
    languages: Vec<String>,
    actions: Vec<stillpost_addon::ActionEntry>,
}

pub struct Addons {
    manifests: Vec<Manifest>,
}

impl Addons {
    pub fn built_in() -> Result<Self, stillpost_addon::Error> {
        let manifests = embedded::FILES
            .iter()
            .filter(|(path, _)| path.ends_with("/addon.toml"))
            .map(|(_, bytes)| Manifest::parse(&String::from_utf8_lossy(bytes)))
            .collect::<Result<_, _>>()?;
        Ok(Self { manifests })
    }

    pub fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.manifests.iter().find(|m| m.id.as_str() == id)
    }

    pub fn views(&self) -> Vec<AddonView> {
        self.manifests
            .iter()
            .map(|m| AddonView {
                id: m.id.as_str().to_owned(),
                title: m
                    .contributes
                    .rail
                    .as_ref()
                    .map_or_else(|| m.id.as_str().to_owned(), |rail| rail.title.clone()),
                slot: m
                    .provides
                    .iter()
                    .find(|c| c.as_str().ends_with(".view") || c.as_str() == "theme")
                    .map(|c| c.as_str().to_owned()),
                url: format!("{ORIGIN}/{}/index.html", m.id.as_str()),
                permissions: m.permissions.iter().map(|p| p.as_str()).collect(),
                languages: m.languages.iter().map(|l| l.as_str().to_owned()).collect(),
                actions: m.contributes.actions.clone(),
            })
            .collect()
    }
}

/// Serves `/<add-on id>/<file>` from the embedded add-ons. HTML gets a CSP that
/// allows only the add-on's own files, no network, and embedding only by the shell.
pub fn serve(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path().trim_start_matches('/');
    let Some((_, bytes)) = embedded::FILES.iter().find(|(served, _)| *served == path) else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(&[][..]))
            .expect("a static response");
    };
    let addon = path.split('/').next().unwrap_or_default();
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, media_type(path))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // A sandboxed view has an opaque origin, so even its own module scripts load cross-origin.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if path.ends_with(".html") {
        response = response.header(header::CONTENT_SECURITY_POLICY, csp(addon));
    }
    response
        .body(Cow::Borrowed(*bytes))
        .expect("a static response")
}

fn csp(addon: &str) -> String {
    let own = format!("{ORIGIN}/{addon}/");
    let messages = stillpost_core::render::message_origin();
    format!(
        "default-src 'none'; script-src {own}; style-src {own}; img-src {own} data:; \
         font-src {own}; connect-src 'none'; frame-src {messages}; base-uri 'none'; \
         form-action 'none'; frame-ancestors {SHELL}"
    )
}

fn media_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str) -> Response<Cow<'static, [u8]>> {
        serve(
            Request::builder()
                .uri(format!("{ORIGIN}{path}"))
                .body(Vec::new())
                .unwrap(),
        )
    }

    #[test]
    fn lists_the_built_in_mail_view() {
        let views = Addons::built_in().unwrap().views();
        let mail = views
            .iter()
            .find(|v| v.slot.as_deref() == Some("mail.view"))
            .unwrap();

        assert_eq!(mail.url, format!("{ORIGIN}/{}/index.html", mail.id));
        assert!(mail.permissions.contains(&"mail:read"));
    }

    #[test]
    fn serves_an_add_on_page_under_a_policy_of_its_own() {
        let response = get("/stillpost.mail-classic/index.html");
        let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(csp.contains(&format!("script-src {ORIGIN}/stillpost.mail-classic/;")));
        assert!(csp.contains("connect-src 'none'"));
    }

    #[test]
    fn lets_the_sandboxed_page_load_its_own_module_scripts() {
        let page = String::from_utf8(get("/stillpost.mail-classic/index.html").into_body().into())
            .unwrap();
        let script = page
            .split("src=\"./")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();

        let response = get(&format!("/stillpost.mail-classic/{script}"));

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    }

    #[test]
    fn serves_nothing_outside_the_embedded_files() {
        for path in [
            "/stillpost.mail-classic/../../Cargo.toml",
            "/stillpost.mail-classic/missing.js",
            "/",
        ] {
            assert_eq!(get(path).status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}
