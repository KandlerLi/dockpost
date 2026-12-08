use std::collections::HashMap;
use std::sync::Once;

use super::*;

const PASSWORD: &str = "correct horse battery staple";

/// Serves canned responses by "METHOD url" and records what was sent.
#[derive(Default)]
struct FakeServer {
    routes: HashMap<String, HttpResponse>,
    log: Mutex<Vec<(String, Option<String>)>>,
    bodies: Mutex<Vec<String>>,
}

impl FakeServer {
    fn route(mut self, key: &str, status: u16, location: Option<&str>, body: &str) -> Self {
        let response = HttpResponse {
            status,
            location: location.map(str::to_owned),
            body: body.to_owned(),
        };
        self.routes.insert(key.to_owned(), response);
        self
    }

    fn requests(&self) -> Vec<(String, Option<String>)> {
        self.log.lock().unwrap().clone()
    }
}

impl Transport for FakeServer {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let method = match request.method {
            Method::Get => "GET",
            Method::Post => "POST",
        };
        let key = format!("{method} {}", request.url);
        if let Some(Body::Json(body) | Body::Form(body)) = &request.body {
            self.bodies.lock().unwrap().push(body.clone());
        }
        self.log
            .lock()
            .unwrap()
            .push((key.clone(), request.authorization));
        Ok(self.routes.get(&key).cloned().unwrap_or(HttpResponse {
            status: 404,
            location: None,
            body: String::new(),
        }))
    }
}

fn mock_keychain() {
    static INIT: Once = Once::new();
    INIT.call_once(|| keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap()));
}

fn session(host: &str) -> String {
    serde_json::json!({
        "capabilities": { "urn:ietf:params:jmap:core": {}, "urn:ietf:params:jmap:mail": {} },
        "accounts": {
            "A13824": {
                "name": "jane@example.com", "isPersonal": true,
                "isReadOnly": false, "accountCapabilities": {}
            }
        },
        "primaryAccounts": { "urn:ietf:params:jmap:mail": "A13824" },
        "username": "jane@example.com",
        "apiUrl": format!("https://{host}/jmap/"),
        "downloadUrl": "", "uploadUrl": "", "eventSourceUrl": "", "state": "s1"
    })
    .to_string()
}

/// A server whose well-known URL redirects to the session on the same host.
fn server(host: &str) -> FakeServer {
    FakeServer::default()
        .route(
            &format!("GET https://{host}/.well-known/jmap"),
            307,
            Some("/jmap/session"),
            "",
        )
        .route(
            &format!("GET https://{host}/jmap/session"),
            200,
            None,
            &session(host),
        )
}

fn core(server: FakeServer) -> Core<FakeServer> {
    mock_keychain();
    Core::new(Cache::open_in_memory().unwrap(), server)
}

#[tokio::test]
async fn adds_an_account_and_keeps_the_password_in_the_keychain_only() {
    mock_keychain();
    let dir = std::env::temp_dir().join(format!("stillpost-core-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::new(
        Cache::open(&dir.join("cache.db")).unwrap(),
        server("add.example.com"),
    );

    let account = core
        .add_jmap_account(
            "add.example.com",
            " jane@example.com ",
            Secret::new(PASSWORD),
        )
        .await
        .unwrap();

    assert_eq!(account.id.0, "jmap:https://add.example.com:A13824");
    assert_eq!(account.server, "https://add.example.com/jmap/session");
    assert_eq!(core.accounts().unwrap(), std::slice::from_ref(&account));
    assert_eq!(
        secrets::load(&account.id).unwrap(),
        Credentials::Basic {
            username: "jane@example.com".to_owned(),
            password: Secret::new(PASSWORD),
        }
    );
    drop(core);
    for file in std::fs::read_dir(&dir).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(PASSWORD), "the password reached the cache");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn never_sends_credentials_to_another_origin() {
    let core = core(FakeServer::default().route(
        "GET https://example.com/.well-known/jmap",
        301,
        Some("https://mail.example.com/jmap/session"),
        "",
    ));

    let error = core
        .add_jmap_account("example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap_err();

    assert!(
        matches!(&error, Error::CrossOriginRedirect(to) if to == "https://mail.example.com/jmap/session")
    );
    assert_eq!(core.http.requests().len(), 1);
}

#[tokio::test]
async fn treats_an_anonymous_session_as_a_rejected_sign_in() {
    let anonymous =
        session("anon.example.com").replace(r#""username":"jane@example.com""#, r#""username":"""#);
    let core = core(FakeServer::default().route(
        "GET https://anon.example.com/.well-known/jmap",
        200,
        None,
        &anonymous,
    ));

    let error = core
        .add_jmap_account("anon.example.com", "jane", Secret::new("wrong"))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Unauthorized));
    assert!(core.accounts().unwrap().is_empty());
}

#[tokio::test]
async fn refuses_plain_http_except_on_loopback() {
    let core = core(FakeServer::default());

    let error = core
        .add_jmap_account("http://mail.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::InsecureServer(_)));
    assert!(core.http.requests().is_empty());
    assert!(session_url("http://localhost:8080").is_ok());
    assert!(session_url("http://127.0.0.1").is_ok());
    assert!(session_url("https://user:pw@mail.example.com").is_err());
}

#[tokio::test]
async fn stores_nothing_when_the_server_rejects_the_password() {
    let core = core(FakeServer::default().route(
        "GET https://reject.example.com/.well-known/jmap",
        401,
        None,
        "",
    ));

    let error = core
        .add_jmap_account("reject.example.com", "jane", Secret::new("wrong"))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Unauthorized));
    assert!(core.accounts().unwrap().is_empty());
    let id = AccountId("jmap:https://reject.example.com:A13824".to_owned());
    assert!(matches!(secrets::load(&id), Err(Error::MissingCredentials)));
}

#[tokio::test]
async fn refreshes_mailboxes_with_the_stored_credentials() {
    let mailboxes = serde_json::json!({
        "methodResponses": [["Mailbox/get", {
            "accountId": "A13824", "state": "m1", "notFound": [],
            "list": [{
                "id": "inbox-id", "name": "Inbox", "parentId": null, "role": "inbox",
                "sortOrder": 1, "totalEmails": 2, "unreadEmails": 1,
                "totalThreads": 2, "unreadThreads": 1
            }]
        }, "c0"]],
        "sessionState": "s1"
    });
    let core = core(server("refresh.example.com").route(
        "POST https://refresh.example.com/jmap/",
        200,
        None,
        &mailboxes.to_string(),
    ));
    let account = core
        .add_jmap_account("refresh.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    let refreshed = core.refresh_mailboxes(&account.id).await.unwrap();

    assert_eq!(refreshed[0].name, "Inbox");
    assert_eq!(core.cache().mailboxes(&account.id).unwrap(), refreshed);
    assert_eq!(
        core.cache()
            .sync_state(&account.id, "Mailbox")
            .unwrap()
            .as_deref(),
        Some("m1")
    );
    let (last, authorization) = core.http.requests().pop().unwrap();
    assert_eq!(last, "POST https://refresh.example.com/jmap/");
    assert_eq!(
        authorization,
        Some(
            Credentials::Basic {
                username: "jane".to_owned(),
                password: Secret::new(PASSWORD)
            }
            .authorization()
        )
    );
}

#[tokio::test]
async fn removing_an_account_deletes_its_credentials_and_cache() {
    let core = core(server("remove.example.com"));
    let account = core
        .add_jmap_account("remove.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    core.remove_account(&account.id).await.unwrap();

    assert!(core.accounts().unwrap().is_empty());
    assert!(matches!(
        secrets::load(&account.id),
        Err(Error::MissingCredentials)
    ));
    assert!(matches!(
        core.refresh_mailboxes(&account.id).await,
        Err(Error::UnknownAccount(_))
    ));
}

const METADATA: &str = r#"{
    "issuer": "https://id.example.com",
    "authorization_endpoint": "https://id.example.com/authorize",
    "token_endpoint": "https://id.example.com/token",
    "registration_endpoint": "https://id.example.com/register",
    "revocation_endpoint": "https://id.example.com/revoke",
    "scopes_supported": ["openid", "email", "offline_access", "groups"]
}"#;

/// Plays the browser: reads the authorization URL and returns to the loopback redirect.
fn browser(code: &'static str) -> impl FnOnce(&Url) -> Result<(), String> {
    move |url: &Url| {
        let param = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
                .unwrap()
        };
        assert_eq!(param("client_id"), "registered-client");
        assert_eq!(param("code_challenge_method"), "S256");
        assert_eq!(param("scope"), "openid email offline_access");
        let redirect = Url::parse(&param("redirect_uri")).unwrap();
        let state = param("state");
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream =
                tokio::net::TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
                    .await
                    .unwrap();
            let request = format!("GET /callback?code={code}&state={state} HTTP/1.1\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut page = String::new();
            stream.read_to_string(&mut page).await.unwrap();
        });
        Ok(())
    }
}

fn oauth_server(host: &str) -> FakeServer {
    server(host)
        .route(
            "GET https://id.example.com/.well-known/oauth-authorization-server",
            200,
            None,
            METADATA,
        )
        .route(
            "POST https://id.example.com/register",
            201,
            None,
            r#"{"client_id":"registered-client"}"#,
        )
        .route(
            "POST https://id.example.com/token",
            200,
            None,
            r#"{"access_token":"at-1","refresh_token":"rt-1","expires_in":3600,"token_type":"Bearer"}"#,
        )
}

#[tokio::test]
async fn signs_in_with_oauth_through_an_identity_provider() {
    let core = core(oauth_server("oauth.example.com"));
    let provider = OAuthProvider {
        issuer: Some("https://id.example.com".to_owned()),
        client_id: None,
    };

    let account = core
        .add_jmap_account_with_oauth("oauth.example.com", &provider, browser("the-code"))
        .await
        .unwrap();

    let Credentials::OAuth {
        client_id,
        access_token,
        refresh_token,
        expires_at,
        ..
    } = secrets::load(&account.id).unwrap()
    else {
        panic!("expected OAuth credentials");
    };
    assert_eq!(client_id, "registered-client");
    assert_eq!(access_token.expose(), "at-1");
    assert_eq!(refresh_token.unwrap().expose(), "rt-1");
    assert!(expires_at.unwrap() > oauth::now());

    let token_form = core.http.bodies.lock().unwrap()[1].clone();
    assert!(token_form.contains("grant_type=authorization_code"));
    assert!(token_form.contains("code=the-code"));
    assert!(token_form.contains("code_verifier="));
    let (session, authorization) = core.http.requests().pop().unwrap();
    assert_eq!(session, "GET https://oauth.example.com/jmap/session");
    assert_eq!(authorization.as_deref(), Some("Bearer at-1"));
}

#[tokio::test]
async fn refreshes_an_expiring_token_and_revokes_it_on_removal() {
    let mailboxes = r#"{"methodResponses":[["Mailbox/get",{"accountId":"A13824","state":"m1",
        "notFound":[],"list":[]},"c0"]],"sessionState":"s1"}"#;
    let core = core(oauth_server("expiry.example.com").route(
        "POST https://expiry.example.com/jmap/",
        200,
        None,
        mailboxes,
    ));
    let account = core
        .add_jmap_account("expiry.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();
    secrets::store(
        &account.id,
        &Credentials::OAuth {
            client_id: "registered-client".to_owned(),
            token_endpoint: "https://id.example.com/token".to_owned(),
            revocation_endpoint: Some("https://id.example.com/revoke".to_owned()),
            access_token: Secret::new("expired"),
            refresh_token: Some(Secret::new("rt-0")),
            expires_at: Some(oauth::now()),
        },
    )
    .unwrap();

    core.refresh_mailboxes(&account.id).await.unwrap();

    let requests = core.http.requests();
    let used: Vec<_> = requests.iter().filter_map(|(_, a)| a.as_deref()).collect();
    assert!(!used.contains(&"Bearer expired"));
    assert_eq!(used.last(), Some(&"Bearer at-1"));
    assert!(
        core.http
            .bodies
            .lock()
            .unwrap()
            .iter()
            .any(|b| b.contains("refresh_token=rt-0"))
    );
    let Credentials::OAuth { refresh_token, .. } = secrets::load(&account.id).unwrap() else {
        panic!("expected OAuth credentials");
    };
    assert_eq!(refresh_token.unwrap().expose(), "rt-1");

    core.remove_account(&account.id).await.unwrap();
    let (last, _) = core.http.requests().pop().unwrap();
    assert_eq!(last, "POST https://id.example.com/revoke");
    assert!(
        core.http
            .bodies
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .contains("token=rt-1")
    );
}

#[tokio::test]
async fn reports_servers_without_oauth() {
    let core = core(server("plain.example.com"));

    let error = core
        .add_jmap_account_with_oauth(
            "plain.example.com",
            &OAuthProvider::default(),
            |_: &Url| -> Result<(), String> { panic!("no browser without OAuth") },
        )
        .await
        .unwrap_err();

    assert!(matches!(error, Error::OAuthUnsupported(_)));
}
