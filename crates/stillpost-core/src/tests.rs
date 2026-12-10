use std::collections::{HashMap, VecDeque};
use std::sync::Once;

use super::*;
use stillpost_model::Timestamp;

const PASSWORD: &str = "correct horse battery staple";

/// Serves canned responses by "METHOD url" and records what was sent. A route answers
/// with its responses in turn and repeats the last one; `listen` streams its body by line.
/// A route without a query answers a URL with one that has no route of its own.
#[derive(Default)]
struct FakeServer {
    routes: Mutex<HashMap<String, VecDeque<HttpResponse>>>,
    log: Mutex<Vec<(String, Option<String>)>>,
    headers: Mutex<Vec<Vec<(String, String)>>>,
    bodies: Mutex<Vec<String>>,
}

impl FakeServer {
    fn route(self, key: &str, status: u16, location: Option<&str>, body: &str) -> Self {
        let response = HttpResponse {
            status,
            location: location.map(str::to_owned),
            headers: location
                .map(|l| vec![("location".to_owned(), l.to_owned())])
                .unwrap_or_default(),
            body: body.to_owned(),
        };
        self.routes
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .push_back(response);
        self
    }

    fn requests(&self) -> Vec<(String, Option<String>)> {
        self.log.lock().unwrap().clone()
    }

    fn respond(&self, request: HttpRequest) -> HttpResponse {
        let key = format!("{} {}", request.method.as_str(), request.url);
        self.headers.lock().unwrap().push(request.headers.clone());
        if let Some(Body::Json(body) | Body::Form(body)) = &request.body {
            self.bodies.lock().unwrap().push(body.clone());
        }
        self.log
            .lock()
            .unwrap()
            .push((key.clone(), request.authorization));
        let mut routes = self.routes.lock().unwrap();
        let not_found = HttpResponse {
            status: 404,
            location: None,
            headers: Vec::new(),
            body: String::new(),
        };
        let key = match key.split_once('?') {
            Some((bare, _)) if !routes.contains_key(&key) => bare.to_owned(),
            _ => key,
        };
        match routes.get_mut(&key) {
            Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
            Some(queue) => queue.front().cloned().unwrap_or(not_found),
            None => not_found,
        }
    }
}

impl Transport for FakeServer {
    /// A route answering status 0 stands for a connection lost before the answer came.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let response = self.respond(request);
        if response.status == 0 {
            return Err(HttpError("connection reset".to_owned()));
        }
        Ok(response)
    }

    async fn listen(
        &self,
        request: HttpRequest,
        on_line: &mut (dyn FnMut(&str) + Send),
    ) -> Result<u16, HttpError> {
        let response = self.respond(request);
        response.body.split('\n').for_each(on_line);
        Ok(response.status)
    }
}

/// A JMAP API response with the given method responses, numbered c0, c1, … in order.
fn jmap(responses: &[serde_json::Value]) -> String {
    let responses: Vec<_> = responses
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (name, arguments) = (r[0].clone(), r[1].clone());
            serde_json::json!([name, arguments, format!("c{i}")])
        })
        .collect();
    serde_json::json!({ "methodResponses": responses, "sessionState": "s1" }).to_string()
}

fn mock_keychain() {
    static INIT: Once = Once::new();
    INIT.call_once(|| keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap()));
}

/// The built-in JMAP provider's add-on ID.
const JMAP: &str = "stillpost.jmap";

fn session(host: &str) -> String {
    serde_json::json!({
        "capabilities": { "urn:ietf:params:jmap:core": {}, "urn:ietf:params:jmap:mail": {} },
        "accounts": {
            "A13824": {
                "name": "jane@example.com", "isPersonal": true,
                "isReadOnly": false, "accountCapabilities": { "urn:ietf:params:jmap:mail": {} }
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
    Core::new(Cache::open_in_memory().unwrap(), server).unwrap()
}

#[tokio::test]
async fn adds_an_account_and_keeps_the_password_in_the_keychain_only() {
    mock_keychain();
    let dir = std::env::temp_dir().join(format!("stillpost-core-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::new(
        Cache::open(&dir.join("cache.db"), &cache_key().unwrap()).unwrap(),
        server("add.example.com"),
    )
    .unwrap();

    let account = core
        .add_account(
            JMAP,
            "add.example.com",
            " jane@example.com ",
            Secret::new(PASSWORD),
        )
        .await
        .unwrap();

    assert_eq!(
        account.id.0,
        "stillpost.jmap:https://add.example.com:A13824"
    );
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
        .add_account(JMAP, "example.com", "jane", Secret::new(PASSWORD))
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
        .add_account(JMAP, "anon.example.com", "jane", Secret::new("wrong"))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Unauthorized));
    assert_eq!(ErrorInfo::from(&error).code, "unauthorized");
    assert!(core.accounts().unwrap().is_empty());
}

#[tokio::test]
async fn refuses_plain_http_except_on_loopback() {
    let core = core(FakeServer::default());

    let error = core
        .add_account(
            JMAP,
            "http://mail.example.com",
            "jane",
            Secret::new(PASSWORD),
        )
        .await
        .unwrap_err();

    assert!(matches!(error, Error::InsecureServer(_)));
    let info = ErrorInfo::from(&error);
    assert_eq!(info.code, "insecure-server");
    assert_eq!(info.message, error.to_string());
    assert!(info.values["server"].starts_with("http://"));
    assert!(core.http.requests().is_empty());
    assert!(server_url("http://localhost:8080").is_ok());
    assert!(server_url("http://127.0.0.1").is_ok());
    assert!(server_url("https://user:pw@mail.example.com").is_err());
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
        .add_account(JMAP, "reject.example.com", "jane", Secret::new("wrong"))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Unauthorized));
    assert!(core.accounts().unwrap().is_empty());
    let id = AccountId("jmap:https://reject.example.com:A13824".to_owned());
    assert!(matches!(secrets::load(&id), Err(Error::MissingCredentials)));
}

#[tokio::test]
async fn syncs_mailboxes_with_the_stored_credentials() {
    let mailboxes = jmap(&[
        serde_json::json!(["Mailbox/get", {
            "accountId": "A13824", "state": "m1", "notFound": [],
            "list": [{
                "id": "inbox-id", "name": "Inbox", "parentId": null, "role": "inbox",
                "sortOrder": 1, "totalEmails": 2, "unreadEmails": 1,
                "totalThreads": 2, "unreadThreads": 1
            }]
        }]),
        query(&[]),
        emails("e1", &[]),
    ]);
    let core = core(server("refresh.example.com").route(
        "POST https://refresh.example.com/jmap/",
        200,
        None,
        &mailboxes,
    ));
    let account = core
        .add_account(JMAP, "refresh.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    core.sync_account(&account.id).await.unwrap();
    let refreshed = core.mailboxes(&account.id).unwrap();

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
        .add_account(JMAP, "remove.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    core.remove_account(&account.id).await.unwrap();

    assert!(core.accounts().unwrap().is_empty());
    assert!(matches!(
        secrets::load(&account.id),
        Err(Error::MissingCredentials)
    ));
    assert!(matches!(
        core.sync_account(&account.id).await,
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
    browser_for(code, "registered-client", "openid email offline_access")
}

/// A browser that checks the authorization URL names `client` and asks for `scope`.
fn browser_for(
    code: &'static str,
    client: &'static str,
    scope: &'static str,
) -> impl FnOnce(&Url) -> Result<(), String> {
    move |url: &Url| {
        let param = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
                .unwrap()
        };
        assert_eq!(param("client_id"), client);
        assert_eq!(param("code_challenge_method"), "S256");
        assert_eq!(param("scope"), scope);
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
        .add_account_with_oauth(JMAP, "oauth.example.com", &provider, browser("the-code"))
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
    // The CalDAV probe for tasks follows the session, so the session is not the last request.
    let (_, authorization) = (core.http.requests().into_iter())
        .find(|(request, _)| request == "GET https://oauth.example.com/jmap/session")
        .unwrap();
    assert_eq!(authorization.as_deref(), Some("Bearer at-1"));
}

#[tokio::test]
async fn refreshes_an_expiring_token_and_revokes_it_on_removal() {
    let responses = jmap(&[mailboxes("m1", &[]), query(&[]), emails("e1", &[])]);
    let core = core(oauth_server("expiry.example.com").route(
        "POST https://expiry.example.com/jmap/",
        200,
        None,
        &responses,
    ));
    let account = core
        .add_account(JMAP, "expiry.example.com", "jane", Secret::new(PASSWORD))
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

    core.sync_account(&account.id).await.unwrap();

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
        .add_account_with_oauth(
            JMAP,
            "plain.example.com",
            &OAuthProvider::default(),
            |_: &Url| -> Result<(), String> { panic!("no browser without OAuth") },
        )
        .await
        .unwrap_err();

    assert!(matches!(error, Error::OAuthUnsupported(_)));
}

fn mailboxes(state: &str, ids: &[&str]) -> serde_json::Value {
    let list: Vec<_> = ids
        .iter()
        .map(|id| {
            serde_json::json!({
                "id": id, "name": id, "parentId": null, "role": null, "sortOrder": 0,
                "totalEmails": 0, "unreadEmails": 0, "totalThreads": 0, "unreadThreads": 0
            })
        })
        .collect();
    serde_json::json!(["Mailbox/get", {
        "accountId": "A13824", "state": state, "notFound": [], "list": list
    }])
}

fn query(ids: &[&str]) -> serde_json::Value {
    serde_json::json!(["Email/query", {
        "accountId": "A13824", "queryState": "q1", "canCalculateChanges": false,
        "position": 0, "ids": ids, "total": ids.len()
    }])
}

/// `Email/get` with one summary per `(id, subject)`, all in the mailbox "inbox-id".
fn emails(state: &str, list: &[(&str, &str)]) -> serde_json::Value {
    let list: Vec<_> = list
        .iter()
        .map(|(id, subject)| {
            serde_json::json!({
                "id": id, "blobId": format!("blob-{id}"), "threadId": format!("t-{id}"),
                "mailboxIds": { "inbox-id": true }, "keywords": {},
                "from": [{ "name": "Joe", "email": "joe@example.com" }], "to": null,
                "subject": subject, "receivedAt": "2026-12-01T09:00:00Z",
                "preview": "", "size": 1024, "hasAttachment": false
            })
        })
        .collect();
    serde_json::json!(["Email/get", {
        "accountId": "A13824", "state": state, "notFound": [], "list": list
    }])
}

fn changes(
    kind: &str,
    old: &str,
    new: &str,
    more: bool,
    changed: [&[&str]; 3],
) -> serde_json::Value {
    let [created, updated, destroyed] = changed;
    serde_json::json!([format!("{kind}/changes"), {
        "accountId": "A13824", "oldState": old, "newState": new, "hasMoreChanges": more,
        "created": created, "updated": updated, "destroyed": destroyed
    }])
}

const API: &str = "POST https://sync.example.com/jmap/";

async fn synced_account(server: FakeServer) -> (Core<FakeServer>, AccountId) {
    let core = core(server);
    let account = core
        .add_account(JMAP, "sync.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();
    (core, account.id)
}

fn subject(core: &Core<FakeServer>, account: &AccountId, email: &str) -> Option<String> {
    core.cache()
        .email(account, email)
        .unwrap()
        .map(|e| e.subject)
}

#[tokio::test]
async fn first_sync_fetches_mailboxes_and_the_newest_emails() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id"]),
        query(&["e1", "e2"]),
        emails("s1", &[("e1", "Hello"), ("e2", "Lunch?")]),
    ]);
    let (core, id) = synced_account(server("sync.example.com").route(API, 200, None, &first)).await;

    let report = core.sync_account(&id).await.unwrap();

    assert_eq!(
        report,
        SyncReport {
            mailboxes: 1,
            emails: 2,
            events: 0,
            tasks: 0,
        }
    );
    assert_eq!(subject(&core, &id, "e2").as_deref(), Some("Lunch?"));
    assert_eq!(
        core.cache()
            .emails_in_mailbox(&id, "inbox-id", 0, 10)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        core.cache().sync_state(&id, "Email").unwrap().as_deref(),
        Some("s1")
    );
    let request = core.http.bodies.lock().unwrap().last().unwrap().clone();
    assert!(request.contains(r#""limit":500"#));
    assert!(request.contains(r#""resultOf":"c1""#));
}

#[tokio::test]
async fn later_syncs_apply_only_the_changes() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id", "old-id"]),
        query(&["e1", "e2"]),
        emails("s1", &[("e1", "Hello"), ("e2", "Lunch?")]),
    ]);
    let delta = jmap(&[
        changes("Mailbox", "m1", "m2", false, [&[], &[], &["old-id"]]),
        mailboxes("m2", &[]),
        mailboxes("m2", &[]),
        changes("Email", "s1", "s2", true, [&["e3"], &["e1"], &["e2"]]),
        emails("s2", &[("e3", "New")]),
        emails("s2", &[("e1", "Hello again")]),
    ]);
    let rest = jmap(&[
        changes("Mailbox", "m2", "m2", false, [&[], &[], &[]]),
        mailboxes("m2", &[]),
        mailboxes("m2", &[]),
        changes("Email", "s2", "s3", false, [&["e4"], &[], &[]]),
        emails("s3", &[("e4", "Later")]),
        emails("s3", &[]),
    ]);
    let server = server("sync.example.com")
        .route(API, 200, None, &first)
        .route(API, 200, None, &delta)
        .route(API, 200, None, &rest);
    let (core, id) = synced_account(server).await;
    core.sync_account(&id).await.unwrap();

    let report = core.sync_account(&id).await.unwrap();

    assert_eq!(
        report,
        SyncReport {
            mailboxes: 1,
            emails: 4,
            events: 0,
            tasks: 0,
        }
    );
    assert_eq!(subject(&core, &id, "e1").as_deref(), Some("Hello again"));
    assert_eq!(subject(&core, &id, "e2"), None);
    assert_eq!(subject(&core, &id, "e3").as_deref(), Some("New"));
    assert_eq!(subject(&core, &id, "e4").as_deref(), Some("Later"));
    assert_eq!(core.cache().mailboxes(&id).unwrap().len(), 1);
    assert_eq!(
        core.cache().sync_state(&id, "Email").unwrap().as_deref(),
        Some("s3")
    );
    let bodies = core.http.bodies.lock().unwrap();
    assert!(bodies[bodies.len() - 2].contains(r#""sinceState":"s1""#));
    assert!(bodies[bodies.len() - 1].contains(r#""sinceState":"s2""#));
}

#[tokio::test]
async fn starts_over_when_the_server_cannot_calculate_changes() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id"]),
        query(&["e1"]),
        emails("s1", &[("e1", "Hello")]),
    ]);
    let expired = jmap(&[
        changes("Mailbox", "m1", "m1", false, [&[], &[], &[]]),
        mailboxes("m1", &[]),
        mailboxes("m1", &[]),
        serde_json::json!(["error", { "type": "cannotCalculateChanges" }]),
        serde_json::json!(["error", { "type": "invalidResultReference" }]),
        serde_json::json!(["error", { "type": "invalidResultReference" }]),
    ]);
    let fresh = jmap(&[
        changes("Mailbox", "m1", "m1", false, [&[], &[], &[]]),
        mailboxes("m1", &[]),
        mailboxes("m1", &[]),
        query(&["e9"]),
        emails("s9", &[("e9", "Fresh")]),
    ]);
    let server = server("sync.example.com")
        .route(API, 200, None, &first)
        .route(API, 200, None, &expired)
        .route(API, 200, None, &fresh);
    let (core, id) = synced_account(server).await;
    core.sync_account(&id).await.unwrap();

    core.sync_account(&id).await.unwrap();

    assert_eq!(subject(&core, &id, "e1"), None);
    assert_eq!(subject(&core, &id, "e9").as_deref(), Some("Fresh"));
    assert_eq!(
        core.cache().sync_state(&id, "Email").unwrap().as_deref(),
        Some("s9")
    );
}

#[tokio::test]
async fn watching_syncs_again_when_the_server_pushes_a_change() {
    let events =
        "https://sync.example.com/events?types={types}&closeafter={closeafter}&ping={ping}";
    let session = session("sync.example.com").replace(
        r#""eventSourceUrl":"""#,
        &format!(r#""eventSourceUrl":"{events}""#),
    );
    let first = jmap(&[
        mailboxes("m1", &[]),
        query(&["e1"]),
        emails("s1", &[("e1", "Hello")]),
    ]);
    let delta = jmap(&[
        changes("Mailbox", "m1", "m1", false, [&[], &[], &[]]),
        mailboxes("m1", &[]),
        mailboxes("m1", &[]),
        changes("Email", "s1", "s2", false, [&["e2"], &[], &[]]),
        emails("s2", &[("e2", "Pushed")]),
        emails("s2", &[]),
    ]);
    let stream = [
        ": connected",
        "event: state",
        r#"data: {"@type":"StateChange","changed":{"A13824":{"Email":"s2"}}}"#,
        "",
    ]
    .join("\n");
    let server = server("sync.example.com")
        .route(
            "GET https://sync.example.com/jmap/session",
            200,
            None,
            &session,
        )
        .route(API, 200, None, &first)
        .route(API, 200, None, &delta)
        .route(
            "GET https://sync.example.com/events?types=Email,Mailbox&closeafter=no&ping=60",
            200,
            None,
            &stream,
        );
    let (core, id) = synced_account(server).await;
    let mut reports = Vec::new();

    core.watch_once(&id, &mut |report| reports.push(report))
        .await
        .unwrap();

    assert_eq!(
        reports,
        [
            SyncReport {
                mailboxes: 0,
                emails: 1,
                events: 0,
                tasks: 0,
            },
            SyncReport {
                mailboxes: 0,
                emails: 1,
                events: 0,
                tasks: 0,
            }
        ]
    );
    assert_eq!(subject(&core, &id, "e2").as_deref(), Some("Pushed"));
}

#[tokio::test]
async fn the_provider_cannot_reach_another_origin() {
    // After sign-in, the session names an API on another host.
    let elsewhere = session("sync.example.com").replace(
        "https://sync.example.com/jmap/",
        "https://evil.example.com/",
    );
    let server = server("sync.example.com").route(
        "GET https://sync.example.com/jmap/session",
        200,
        None,
        &elsewhere,
    );
    let core = core(server);
    let id = core
        .add_account(JMAP, "sync.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap()
        .id;

    let error = core.sync_account(&id).await.unwrap_err();

    assert!(matches!(&error, Error::NotPermitted(reason) if reason.contains("evil.example.com")));
    assert!(
        core.http
            .requests()
            .iter()
            .all(|(request, _)| !request.contains("evil.example.com"))
    );
}

const RENEW_API: &str = "POST https://renew.example.com/jmap/";

#[tokio::test]
async fn renews_a_rejected_token_and_retries_once() {
    let first = jmap(&[mailboxes("m1", &[]), query(&[]), emails("s1", &[])]);
    let core = core(
        oauth_server("renew.example.com")
            .route(RENEW_API, 401, None, "")
            .route(RENEW_API, 200, None, &first),
    );
    let account = core
        .add_account(JMAP, "renew.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();
    secrets::store(
        &account.id,
        &Credentials::OAuth {
            client_id: "registered-client".to_owned(),
            token_endpoint: "https://id.example.com/token".to_owned(),
            revocation_endpoint: None,
            access_token: Secret::new("revoked"),
            refresh_token: Some(Secret::new("rt-0")),
            expires_at: None,
        },
    )
    .unwrap();

    core.sync_account(&account.id).await.unwrap();

    let posts: Vec<_> = core
        .http
        .requests()
        .into_iter()
        .filter(|(request, _)| request == RENEW_API)
        .map(|(_, authorization)| authorization.unwrap())
        .collect();
    assert_eq!(posts, ["Bearer revoked", "Bearer at-1"]);
    assert_eq!(
        core.cache()
            .sync_state(&account.id, "Email")
            .unwrap()
            .as_deref(),
        Some("s1")
    );
}

fn addon(permissions: &str) -> stillpost_addon::Manifest {
    stillpost_addon::Manifest::parse(&format!(
        "id = \"org.example.view\"\nversion = \"0.1.0\"\npermissions = {permissions}"
    ))
    .unwrap()
}

#[tokio::test]
async fn add_ons_reach_mail_only_with_the_mail_read_permission() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id"]),
        query(&["e1"]),
        emails("s1", &[("e1", "Hello")]),
    ]);
    let (core, id) = synced_account(server("sync.example.com").route(API, 200, None, &first)).await;
    core.sync_account(&id).await.unwrap();
    let reader = addon(r#"["mail:read"]"#);
    let stranger = addon(r#"["tasks:read"]"#);

    for method in ["mail.accounts", "mail.mailboxes", "mail.emails"] {
        let error = core
            .addon_call(&stranger, method, serde_json::json!({}))
            .await
            .unwrap_err();
        assert!(
            matches!(&error, Error::NotPermitted(reason) if reason.contains("mail:read")),
            "{method}: {error}"
        );
    }

    let accounts = core
        .addon_call(&reader, "mail.accounts", serde_json::json!(null))
        .await
        .unwrap();
    assert_eq!(accounts[0]["id"], id.0.as_str());
    let folders = core
        .addon_call(
            &reader,
            "mail.mailboxes",
            serde_json::json!({ "account": id.0 }),
        )
        .await
        .unwrap();
    assert_eq!(folders[0]["id"], "inbox-id");
    let page = core
        .addon_call(
            &reader,
            "mail.emails",
            serde_json::json!({ "account": id.0, "mailbox": "inbox-id", "limit": 10 }),
        )
        .await
        .unwrap();
    assert_eq!(page[0]["subject"], "Hello");
    assert_eq!(page[0]["receivedAt"], "2026-12-01T09:00:00Z");
}

#[tokio::test]
async fn refuses_unknown_core_functions_and_malformed_parameters() {
    let core = core(FakeServer::default());
    let reader = addon(r#"["mail:read"]"#);

    let unknown = core
        .addon_call(&reader, "secrets.read", serde_json::json!({}))
        .await
        .unwrap_err();
    let malformed = core
        .addon_call(
            &reader,
            "mail.mailboxes",
            serde_json::json!({ "acount": "x" }),
        )
        .await
        .unwrap_err();

    assert!(matches!(unknown, Error::UnknownMethod(_)));
    assert!(matches!(malformed, Error::InvalidParams(_)));
}

fn body(id: &str, html: &str) -> serde_json::Value {
    serde_json::json!(["Email/get", {
        "accountId": "A13824", "state": "s1", "notFound": [], "list": [{
            "id": id,
            "htmlBody": [{ "partId": "1", "size": 64, "type": "text/html" }],
            "textBody": [],
            "bodyValues": { "1": { "value": html, "isTruncated": false } }
        }]
    }])
}

#[tokio::test]
async fn renders_a_message_safely_and_loads_images_once_the_sender_is_trusted() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id"]),
        query(&["e1"]),
        emails("s1", &[("e1", "Hello")]),
    ]);
    let html = "<script>alert(1)</script><p>Hi</p><img src=\"https://t.example/p.gif\">";
    let message = jmap(&[body("e1", html)]);
    let server = server("sync.example.com")
        .route(API, 200, None, &first)
        .route(API, 200, None, &message)
        .route(API, 200, None, &message);
    let (core, id) = synced_account(server).await;
    core.sync_account(&id).await.unwrap();
    let reader = addon(r#"["mail:read", "mail:write"]"#);
    let params = serde_json::json!({ "account": id.0, "email": "e1" });

    let shown = core
        .addon_call(&reader, "mail.message", params.clone())
        .await
        .unwrap();
    let url = shown["url"].as_str().unwrap();
    let token = url
        .strip_prefix(&format!("{}/", crate::render::message_origin()))
        .unwrap();
    let page = core.rendered(token).unwrap();
    assert_eq!(shown["remoteBlocked"], true);
    assert!(page.html.contains("<p>Hi</p>"));
    assert!(!page.html.contains("<script") && !page.html.contains("t.example"));
    assert!(core.rendered("guessed").is_none());

    core.addon_call(&reader, "mail.allowRemoteContent", params.clone())
        .await
        .unwrap();
    let trusted = core
        .addon_call(&reader, "mail.message", params)
        .await
        .unwrap();
    assert_eq!(trusted["remoteBlocked"], false);
    assert_eq!(trusted["remoteAllowed"], true);
}

#[tokio::test]
async fn archiving_moves_the_email_on_the_server_and_in_the_cache() {
    let first = jmap(&[
        mailboxes("m1", &["inbox-id", "archive-id"]),
        query(&["e1"]),
        emails("s1", &[("e1", "Hello")]),
    ]);
    let updated = jmap(&[serde_json::json!(["Email/set", {
        "accountId": "A13824", "oldState": "s1", "newState": "s2", "updated": { "e1": null }
    }])]);
    let refused = jmap(&[serde_json::json!(["Email/set", {
        "accountId": "A13824", "oldState": "s2", "newState": "s2",
        "notUpdated": { "e1": { "type": "notFound" } }
    }])]);
    let server = server("sync.example.com")
        .route(API, 200, None, &first)
        .route(API, 200, None, &updated)
        .route(API, 200, None, &refused);
    let (core, id) = synced_account(server).await;
    core.sync_account(&id).await.unwrap();
    let writer = addon(r#"["mail:read", "mail:write"]"#);
    let archive = serde_json::json!({
        "account": id.0, "email": "e1", "mailboxes": ["archive-id"], "seen": true
    });

    let read_only = core
        .addon_call(&addon(r#"["mail:read"]"#), "mail.update", archive.clone())
        .await;
    core.addon_call(&writer, "mail.update", archive.clone())
        .await
        .unwrap();
    let refusal = core
        .addon_call(&writer, "mail.update", archive)
        .await
        .unwrap_err();

    assert!(matches!(read_only, Err(Error::NotPermitted(_))));
    let cached = core.cache().email(&id, "e1").unwrap().unwrap();
    assert_eq!(cached.mailboxes, ["archive-id"]);
    assert!(cached.flags.seen);
    assert!(refusal.to_string().contains("notFound"), "{refusal}");
    let counts: Vec<_> = core
        .cache()
        .mailboxes(&id)
        .unwrap()
        .into_iter()
        .map(|m| (m.remote_id, m.total, m.unread))
        .collect();
    assert!(
        counts.contains(&("archive-id".to_owned(), 1, 0)),
        "{counts:?}"
    );
}

#[tokio::test]
async fn add_ons_keep_settings_of_their_own_without_any_permission() {
    let core = core(FakeServer::default());
    let mine = addon("[]");
    let other = stillpost_addon::Manifest::parse(
        "id = \"org.example.other\"\nversion = \"0.1.0\"\npermissions = []",
    )
    .unwrap();
    let get = serde_json::json!({ "key": "folders" });
    let order = serde_json::json!({ "order": ["inbox-id", "archive-id"] });

    core.addon_call(
        &mine,
        "storage.set",
        serde_json::json!({ "key": "folders", "value": order }),
    )
    .await
    .unwrap();

    assert_eq!(
        core.addon_call(&mine, "storage.get", get.clone())
            .await
            .unwrap(),
        order
    );
    assert_eq!(
        core.addon_call(&other, "storage.get", get.clone())
            .await
            .unwrap(),
        serde_json::Value::Null
    );
    let huge = serde_json::json!({ "key": "big", "value": "x".repeat(2 << 20) });
    let refused = core.addon_call(&mine, "storage.set", huge).await;
    assert!(
        matches!(refused, Err(Error::InvalidParams(_))),
        "{refused:?}"
    );
    core.addon_call(
        &mine,
        "storage.set",
        serde_json::json!({ "key": "folders", "value": null }),
    )
    .await
    .unwrap();
    assert_eq!(
        core.addon_call(&mine, "storage.get", get).await.unwrap(),
        serde_json::Value::Null
    );
}

/// What sending needs to know first: the drafts and sent folders, and an identity.
fn compose_context() -> String {
    jmap(&[
        serde_json::json!(["Mailbox/get", { "accountId": "A13824", "state": "m1", "notFound": [], "list": [
            { "id": "drafts-id", "name": "Drafts", "parentId": null, "role": "drafts", "sortOrder": 0,
              "totalEmails": 0, "unreadEmails": 0, "totalThreads": 0, "unreadThreads": 0 },
            { "id": "sent-id", "name": "Sent", "parentId": null, "role": "sent", "sortOrder": 0,
              "totalEmails": 0, "unreadEmails": 0, "totalThreads": 0, "unreadThreads": 0 }
        ] }]),
        serde_json::json!(["Identity/get", { "accountId": "A13824", "state": "i1", "notFound": [],
            "list": [{ "id": "identity-id", "name": "Jane", "email": "jane@example.com" }] }]),
    ])
}

/// The answer to looking up a message by its `Message-ID`.
fn found(emails: serde_json::Value) -> String {
    jmap(&[
        serde_json::json!(["Email/query", { "accountId": "A13824", "queryState": "q", "canCalculateChanges": false,
            "position": 0, "ids": [], "total": 0 }]),
        serde_json::json!(["Email/get", { "accountId": "A13824", "state": "s", "notFound": [], "list": emails }]),
    ])
}

fn created(key: &str, id: &str) -> serde_json::Value {
    serde_json::json!({ key: { "id": id } })
}

fn draft_message() -> serde_json::Value {
    serde_json::json!({ "to": [{ "email": "joe@example.com" }], "subject": "Hi", "text": "Hello Joe" })
}

fn submissions(server: &FakeServer) -> usize {
    let bodies = server.bodies.lock().unwrap();
    bodies
        .iter()
        .filter(|b| b.contains("EmailSubmission/set"))
        .count()
}

#[tokio::test]
async fn a_message_sent_while_the_answer_is_lost_goes_out_exactly_once() {
    let server = server("sync.example.com")
        .route(API, 200, None, &compose_context())
        .route(API, 200, None, &found(serde_json::json!([])))
        .route(API, 0, None, "")
        .route(API, 200, None, &compose_context())
        .route(
            API,
            200,
            None,
            &found(serde_json::json!([{ "id": "m1", "keywords": { "$seen": true } }])),
        );
    let (core, id) = synced_account(server).await;
    let writer = addon(r#"["mail:write", "mail:send"]"#);
    // Marked as saved, so the flush only sends and needs no answers for saving drafts.
    core.cache()
        .put_draft(&stillpost_cache::Draft {
            id: "d1".to_owned(),
            account: id.clone(),
            message: draft_message().to_string(),
            remote_id: None,
            saved: true,
            updated_at_ms: 1,
        })
        .unwrap();

    let first = core
        .addon_call(
            &writer,
            "mail.send",
            serde_json::json!({ "account": id.0, "draft": "d1" }),
        )
        .await
        .unwrap();
    let waiting = core.outbox(&id).unwrap();
    let refusals = core.flush(&id).await.unwrap();

    assert_eq!(first["queued"], true);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].attempts, 1);
    assert!(refusals.is_empty());
    assert!(core.outbox(&id).unwrap().is_empty());
    assert!(core.cache().drafts(&id).unwrap().is_empty());
    assert_eq!(
        submissions(&core.http),
        1,
        "the retry found the message and did not send it again"
    );
}

#[tokio::test]
async fn a_draft_changed_elsewhere_keeps_both_versions() {
    let first_save = jmap(&[serde_json::json!(["Email/set", {
        "accountId": "A13824", "oldState": "1", "newState": "2", "created": created("new", "m1")
    }])]);
    let conflicting_save = jmap(&[serde_json::json!(["Email/set", {
        "accountId": "A13824", "oldState": "3", "newState": "4", "created": created("new", "m2"),
        "notDestroyed": { "m1": { "type": "notFound" } }
    }])]);
    let server = server("sync.example.com")
        .route(API, 200, None, &compose_context())
        .route(API, 200, None, &first_save)
        .route(API, 200, None, &compose_context())
        .route(API, 200, None, &conflicting_save);
    let (core, id) = synced_account(server).await;
    let writer = addon(r#"["mail:write"]"#);

    let saved = core
        .addon_call(
            &writer,
            "mail.saveDraft",
            serde_json::json!({ "account": id.0, "message": draft_message() }),
        )
        .await
        .unwrap();
    let draft = saved["id"].as_str().unwrap();
    core.addon_call(
        &writer,
        "mail.saveDraft",
        serde_json::json!({ "account": id.0, "draft": draft, "message": { "subject": "Edited", "to": [] } }),
    )
    .await
    .unwrap();

    let kept = core.cache().draft(&id, draft).unwrap().unwrap();
    assert!(kept.saved);
    assert_eq!(kept.remote_id.as_deref(), Some("m2"));
    assert!(kept.message.contains("Edited"));
    let bodies = core.http.bodies.lock().unwrap();
    assert!(bodies.last().unwrap().contains(r#""destroy":["m1"]"#));
}

#[tokio::test]
async fn a_refused_message_waits_in_the_outbox_until_the_user_edits_it() {
    let refused = jmap(&[
        serde_json::json!(["Email/set", { "accountId": "A13824", "oldState": "1", "newState": "2",
            "created": created("new", "m1") }]),
        serde_json::json!(["EmailSubmission/set", { "accountId": "A13824", "oldState": "1", "newState": "1",
            "notCreated": { "send": { "type": "forbiddenToSend", "description": "quota" } } }]),
    ]);
    let server = server("sync.example.com")
        .route(API, 200, None, &compose_context())
        .route(API, 200, None, &found(serde_json::json!([])))
        .route(API, 200, None, &refused)
        .route(API, 200, None, &compose_context())
        .route(API, 200, None, &jmap(&[serde_json::json!(["Email/set", {
            "accountId": "A13824", "oldState": "2", "newState": "3", "created": created("new", "m2")
        }])]));
    let (core, id) = synced_account(server).await;
    let sender = addon(r#"["mail:read", "mail:write", "mail:send"]"#);
    core.cache()
        .put_draft(&stillpost_cache::Draft {
            id: "d1".to_owned(),
            account: id.clone(),
            message: draft_message().to_string(),
            remote_id: None,
            saved: true,
            updated_at_ms: 1,
        })
        .unwrap();

    let error = core
        .addon_call(
            &sender,
            "mail.send",
            serde_json::json!({ "account": id.0, "draft": "d1" }),
        )
        .await
        .unwrap_err();
    let outbox = core
        .addon_call(
            &sender,
            "mail.outbox",
            serde_json::json!({ "account": id.0 }),
        )
        .await
        .unwrap();
    core.addon_call(
        &sender,
        "mail.editSend",
        serde_json::json!({ "account": id.0, "id": outbox[0]["id"] }),
    )
    .await
    .unwrap();

    assert!(error.to_string().contains("forbiddenToSend"), "{error}");
    assert_eq!(outbox[0]["failed"], true);
    assert_eq!(outbox[0]["error"]["code"], error.code());
    assert!(
        outbox[0]["error"]["values"]["detail"]
            .as_str()
            .unwrap()
            .contains("forbiddenToSend")
    );
    assert_eq!(outbox[0]["subject"], "Hi");
    assert!(core.outbox(&id).unwrap().is_empty());
    let drafts = core.cache().drafts(&id).unwrap();
    assert!(drafts[0].message.contains("Hello Joe"));
}

const TEST_PROVIDER: &[u8] = include_bytes!(env!("STILLPOST_TEST_PROVIDER"));

/// The misbehaving test provider under tight limits, and an account it serves as `remote_id`.
async fn misbehaving(
    remote_id: &str,
) -> (addons::Instance<FakeServer>, addons::Provider<FakeServer>) {
    mock_keychain();
    let component = wasmtime::component::Component::new(addons::engine(), TEST_PROVIDER).unwrap();
    let limits = addons::Limits {
        fuel: 100_000_000,
        memory: 16 << 20,
        time: std::time::Duration::from_secs(10),
    };
    let manifest = "id = \"org.example.test\"\nversion = \"0.1.0\"\nprovides = [\"mail.store\"]";
    let provider = addons::Provider::load(manifest, &component, limits).unwrap();
    let account = Account {
        id: AccountId(format!("test:{remote_id}")),
        provider: "org.example.test".to_owned(),
        remote_id: remote_id.to_owned(),
        name: "test".to_owned(),
        server: "https://limits.example.com/".to_owned(),
        contracts: Vec::new(),
    };
    let basic = Credentials::Basic {
        username: "jane".to_owned(),
        password: Secret::new(PASSWORD),
    };
    secrets::store(&account.id, &basic).unwrap();
    let http = std::sync::Arc::new(FakeServer::default());
    (provider.start(http, &account).await.unwrap(), provider)
}

fn no_states() -> addons::States {
    addons::States {
        mailboxes: None,
        emails: None,
    }
}

#[tokio::test]
async fn stops_a_component_that_computes_forever() {
    let (mut looping, _) = misbehaving("loop").await;

    let error = looping.sync(&no_states()).await.unwrap_err();

    assert!(
        matches!(&error, Error::Addon(reason) if reason.contains("computing budget")),
        "{error}"
    );
    let (mut next, _) = misbehaving("quiet").await;
    assert!(next.sync(&no_states()).await.is_ok());
}

#[tokio::test]
async fn stops_a_component_that_allocates_without_limit() {
    let (mut hungry, _) = misbehaving("allocate").await;

    let error = hungry.sync(&no_states()).await.unwrap_err();

    assert!(
        matches!(&error, Error::Addon(reason) if reason.contains("more than 16 MiB of memory")),
        "{error}"
    );
    let (mut next, _) = misbehaving("quiet").await;
    assert!(next.sync(&no_states()).await.is_ok());
}

#[tokio::test]
async fn hands_no_oversized_response_to_a_provider() {
    let huge = " ".repeat((64 << 20) + 1);
    let core = core(server("large.example.com").route(
        "POST https://large.example.com/jmap/",
        200,
        None,
        &huge,
    ));
    let account = core
        .add_account(JMAP, "large.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    let error = core.sync_account(&account.id).await.unwrap_err();

    assert!(
        matches!(&error, Error::NotPermitted(reason) if reason.contains("larger than 64 MiB")),
        "{error}"
    );
}

#[tokio::test]
async fn finds_the_server_behind_an_address_at_its_mail_host() {
    let core = core(
        FakeServer::default()
            .route(
                "GET https://mail.example.org/.well-known/jmap",
                307,
                Some("/jmap/session"),
                "",
            )
            .route("GET https://mail.example.org/jmap/session", 401, None, "")
            .route(
                "GET https://mail.example.org/.well-known/oauth-authorization-server",
                200,
                None,
                METADATA,
            ),
    );

    let found = core.discover(" jane@example.org ").await.unwrap();

    assert_eq!(
        found,
        [Service {
            provider: "stillpost.jmap".to_owned(),
            server: "https://mail.example.org/.well-known/jmap".to_owned(),
            sign_in: vec![
                stillpost_addon::SignIn::Browser,
                stillpost_addon::SignIn::Password
            ],
            ask_identity_provider: true,
        }]
    );
    assert!(core.http.requests().iter().all(|(_, auth)| auth.is_none()));
}

#[tokio::test]
async fn finds_nothing_behind_a_web_site_or_a_redirect_elsewhere() {
    let core = core(
        FakeServer::default()
            .route(
                "GET https://example.org/.well-known/jmap",
                200,
                None,
                "<html>Welcome</html>",
            )
            .route(
                "GET https://mail.example.org/.well-known/jmap",
                302,
                Some("https://login.example.net/"),
                "",
            ),
    );

    assert!(core.discover("jane@example.org").await.unwrap().is_empty());
    assert!(
        core.http
            .requests()
            .iter()
            .all(|(url, _)| !url.contains("example.net"))
    );
    let found = core.discover("sync.example.com").await.unwrap();
    assert!(found.is_empty());
    assert!(matches!(
        core.discover("http://mail.example.org").await,
        Err(Error::InsecureServer(_))
    ));
}

#[tokio::test]
async fn offers_a_password_sign_in_when_the_server_has_no_oauth() {
    let core = core(server("sync.example.com"));

    let found = core.discover("sync.example.com").await.unwrap();

    assert_eq!(found[0].server, "https://sync.example.com/.well-known/jmap");
    assert_eq!(found[0].sign_in, [stillpost_addon::SignIn::Password]);
    assert_eq!(core.account_providers()[0].id, JMAP);
}

#[tokio::test]
async fn signing_in_again_keeps_the_accounts_id() {
    let core = core(server("again.example.com"));
    let earlier = Account {
        id: AccountId("jmap:https://again.example.com:A13824".to_owned()),
        provider: JMAP.to_owned(),
        remote_id: "A13824".to_owned(),
        name: "jane@example.com".to_owned(),
        server: "https://again.example.com/jmap/session".to_owned(),
        contracts: Vec::new(),
    };
    core.cache().upsert_account(&earlier).unwrap();

    let account = core
        .add_account(JMAP, "again.example.com", "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    assert_eq!(account.id, earlier.id);
    assert_eq!(core.accounts().unwrap().len(), 1);
}

#[tokio::test]
async fn a_provider_signs_in_to_a_service_that_is_not_mail() {
    let mut core = core(FakeServer::default().route(
        "PROPFIND https://tickets.example.com/",
        200,
        None,
        "Jane's desk",
    ));
    let component = wasmtime::component::Component::new(addons::engine(), TEST_PROVIDER).unwrap();
    let manifest = "id = \"org.example.tickets\"\nversion = \"0.1.0\"\n\
                    provides = [\"org.example.tickets\"]\n\
                    [contributes.account]\nsign-in = [\"password\"]";
    core.install(addons::Provider::load(manifest, &component, addons::Limits::PROVIDER).unwrap());
    let view = addon(r#"["mail:read"]"#);

    let account = core
        .add_account(
            "org.example.tickets",
            "tickets.example.com",
            "jane",
            Secret::new(PASSWORD),
        )
        .await
        .unwrap();

    assert_eq!(account.name, "Jane's desk");
    assert_eq!(account.provider, "org.example.tickets");
    assert_eq!(
        core.http.headers.lock().unwrap().as_slice(),
        [vec![("depth".to_owned(), "0".to_owned())]]
    );
    assert!(account.uses("org.example.tickets") && !account.uses("mail.store"));
    assert_eq!(
        core.addon_call(&view, "mail.accounts", serde_json::json!(null))
            .await
            .unwrap(),
        serde_json::json!([])
    );
    assert!(matches!(
        core.sync_account(&account.id).await,
        Err(Error::Addon(reason)) if reason.contains("serves no mail")
    ));
}

#[tokio::test]
async fn an_installed_provider_serves_accounts_and_leaves_nothing_when_uninstalled() {
    let dir = std::env::temp_dir().join(format!("stillpost-install-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = core(FakeServer::default().route(
        "PROPFIND https://tickets.example.com/",
        200,
        None,
        "Jane's desk",
    ))
    .with_addon_data(&dir, [7; 32]);
    let manifest = "id = \"org.example.tickets\"\nversion = \"0.1.0\"\n\
                    provides = [\"tickets.store\"]\n\
                    [contributes.account]\nsign-in = [\"password\"]";
    let package = stillpost_addon::Package {
        manifest: stillpost_addon::Manifest::parse(manifest).unwrap(),
        files: [(
            stillpost_addon::COMPONENT.to_owned(),
            TEST_PROVIDER.to_vec(),
        )]
        .into(),
        signed: false,
    };
    let tickets = "org.example.tickets";

    core.install_provider(&package).unwrap();
    let account = core
        .add_account(
            tickets,
            "tickets.example.com",
            "jane",
            Secret::new(PASSWORD),
        )
        .await
        .unwrap();
    std::fs::write(dir.join(format!("{tickets}.db")), b"").unwrap();
    core.cache()
        .set_addon_value(tickets, "k", Some("1"))
        .unwrap();

    assert!(matches!(
        core.uninstall_addon(tickets),
        Err(Error::AddonInUse(_))
    ));
    assert!(matches!(
        core.uninstall_addon(JMAP),
        Err(Error::BuiltInAddon(_))
    ));
    assert!(matches!(
        core.install_provider(&stillpost_addon::Package {
            manifest: stillpost_addon::Manifest::parse(&manifest.replace(tickets, JMAP)).unwrap(),
            ..package.clone()
        }),
        Err(Error::BuiltInAddon(_))
    ));
    core.remove_account(&account.id).await.unwrap();
    core.uninstall_addon(tickets).unwrap();
    assert!(core.account_providers().iter().all(|p| p.id != tickets));
    assert!(!dir.join(format!("{tickets}.db")).exists());
    assert_eq!(core.cache().addon_value(tickets, "k").unwrap(), None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_cache_key_is_created_once_and_kept_in_the_keychain() {
    mock_keychain();

    let key = cache_key().unwrap();

    assert_eq!(cache_key().unwrap(), key);
    assert_ne!(key, [0; 32]);
}

#[tokio::test]
async fn a_provider_keeps_its_own_database_and_reaches_no_other() {
    let (mut first, provider) = misbehaving("database").await;
    let account = Account {
        id: AccountId("test:database".to_owned()),
        provider: "org.example.test".to_owned(),
        remote_id: "database".to_owned(),
        name: "test".to_owned(),
        server: "https://limits.example.com/".to_owned(),
        contracts: Vec::new(),
    };

    let once = first.sync(&no_states()).await.unwrap();
    let mut again = provider
        .start(std::sync::Arc::new(FakeServer::default()), &account)
        .await
        .unwrap();
    let twice = again.sync(&no_states()).await.unwrap();
    let (mut other, _) = misbehaving("database").await;
    let elsewhere = other.sync(&no_states()).await.unwrap();

    assert_eq!(once.mailboxes[0].total, 1);
    assert_eq!(
        twice.mailboxes[0].total, 2,
        "the database outlives an instance"
    );
    assert_eq!(
        elsewhere.mailboxes[0].total, 1,
        "another provider has its own"
    );
    assert_eq!(
        once.mailboxes[0].unread, 1,
        "the mail cache stayed out of reach"
    );
}

const GRAPH: &str = "https://graph.microsoft.com/v1.0";

/// A Graph message as `messages/delta` returns it.
fn graph_message(id: &str, folder: &str, subject: &str, read: bool) -> serde_json::Value {
    serde_json::json!({
        "@odata.etag": "W/\"CQAAABYAAAA\"", "id": id, "conversationId": "AAQkConv1",
        "parentFolderId": folder, "isRead": read, "isDraft": false,
        "flag": { "flagStatus": "notFlagged" },
        "from": { "emailAddress": { "name": "Joe", "address": "joe@example.com" } },
        "toRecipients": [{ "emailAddress": { "name": "Jane Doe", "address": "jane@example.com" } }],
        "subject": subject, "receivedDateTime": "2026-12-01T09:30:00Z",
        "bodyPreview": "See you at noon", "hasAttachments": false
    })
}

fn graph_folder(id: &str, name: &str, parent: &str, total: u64) -> serde_json::Value {
    serde_json::json!({
        "id": id, "displayName": name, "parentFolderId": parent, "childFolderCount": 0,
        "unreadItemCount": 1, "totalItemCount": total, "isHidden": false
    })
}

/// An Outlook.com account as Graph serves it: folders on two delta pages, the inbox's
/// messages on two, then a later round that marks one read and removes the other.
fn graph_server() -> FakeServer {
    let delta = |folder: &str| format!("GET {GRAPH}/me/mailFolders/{folder}/messages/delta");
    let link = |query: &str| format!("{GRAPH}/me/mailFolders/AQMkInbox/messages/delta?{query}");
    let empty = |folder: &str| {
        serde_json::json!({ "value": [],
            "@odata.deltaLink": format!("{GRAPH}/me/mailFolders/{folder}/messages/delta?$deltatoken=e") })
        .to_string()
    };
    let batch = serde_json::json!({ "responses": [
        { "id": "inbox", "status": 200, "body": { "id": "AQMkInbox" } },
        { "id": "archive", "status": 404, "body": { "error": { "code": "ErrorFolderNotFound", "message": "Not found" } } },
        { "id": "drafts", "status": 200, "body": { "id": "AQMkDrafts" } },
        { "id": "sentitems", "status": 200, "body": { "id": "AQMkSent" } },
        { "id": "junkemail", "status": 404, "body": {} },
        { "id": "deleteditems", "status": 404, "body": {} }
    ] });
    FakeServer::default()
        .route(
            &format!("GET {GRAPH}/me?$select=id,displayName,mail,userPrincipalName"),
            200,
            None,
            r#"{"id":"7c2a1b5e9d3f4a60","displayName":"Jane Doe","mail":null,"userPrincipalName":"jane@example.com"}"#,
        )
        .route(
            &format!("GET {GRAPH}/me/mailFolders/delta"),
            200,
            None,
            &serde_json::json!({
                "value": [graph_folder("AQMkInbox", "Inbox", "AQMkRoot", 2), graph_folder("AQMkDrafts", "Drafts", "AQMkRoot", 0)],
                "@odata.nextLink": format!("{GRAPH}/me/mailFolders/delta?$skiptoken=f2")
            })
            .to_string(),
        )
        .route(
            &format!("GET {GRAPH}/me/mailFolders/delta?$skiptoken=f2"),
            200,
            None,
            &serde_json::json!({
                "value": [graph_folder("AQMkSent", "Sent Items", "AQMkRoot", 0), graph_folder("AQMkReceipts", "Receipts", "AQMkInbox", 0)],
                "@odata.deltaLink": format!("{GRAPH}/me/mailFolders/delta?$deltatoken=f")
            })
            .to_string(),
        )
        .route(&format!("POST {GRAPH}/$batch"), 200, None, &batch.to_string())
        .route(&format!("GET {GRAPH}/me/calendars"), 200, None, r#"{"value":[]}"#)
        .route(&format!("GET {GRAPH}/me/todo/lists"), 200, None, r#"{"value":[]}"#)
        .route(
            &delta("AQMkInbox"),
            200,
            None,
            &serde_json::json!({ "value": [graph_message("AAMk1", "AQMkInbox", "Lunch?", false)],
                "@odata.nextLink": link("$skiptoken=m2") })
            .to_string(),
        )
        .route(
            &format!("GET {}", link("$skiptoken=m2")),
            200,
            None,
            &serde_json::json!({ "value": [graph_message("AAMk2", "AQMkInbox", "Invoice", false)],
                "@odata.deltaLink": link("$deltatoken=m3") })
            .to_string(),
        )
        .route(
            &format!("GET {}", link("$deltatoken=m3")),
            200,
            None,
            &serde_json::json!({ "value": [
                    graph_message("AAMk1", "AQMkInbox", "Lunch?", true),
                    { "id": "AAMk2", "@removed": { "reason": "deleted" } }
                ],
                "@odata.deltaLink": link("$deltatoken=m4") })
            .to_string(),
        )
        .route(&delta("AQMkDrafts"), 200, None, &empty("AQMkDrafts"))
        .route(&delta("AQMkSent"), 200, None, &empty("AQMkSent"))
        .route(&delta("AQMkReceipts"), 200, None, &empty("AQMkReceipts"))
}

async fn graph_account(server: FakeServer) -> (Core<FakeServer>, Account) {
    let core = core(server);
    let account = core
        .add_account("stillpost.graph", GRAPH, "jane", Secret::new(PASSWORD))
        .await
        .unwrap();
    (core, account)
}

#[tokio::test]
async fn syncs_an_outlook_account_from_graph_deltas() {
    let server = graph_server().route(&format!("PATCH {GRAPH}/me/messages/AAMk1"), 200, None, "{}");
    let (core, account) = graph_account(server).await;
    let id = &account.id;

    core.sync_account(id).await.unwrap();

    assert_eq!(account.name, "jane@example.com");
    assert_eq!(account.server, GRAPH);
    let mailboxes = core.cache().mailboxes(id).unwrap();
    let mailbox = |name: &str| mailboxes.iter().find(|m| m.name == name).unwrap();
    assert_eq!(mailboxes.len(), 4);
    assert_eq!(mailbox("Inbox").role, Some(stillpost_model::Role::Inbox));
    assert_eq!(
        mailbox("Sent Items").role,
        Some(stillpost_model::Role::Sent)
    );
    assert_eq!(
        mailbox("Inbox").parent,
        None,
        "the hidden root is no parent"
    );
    assert_eq!(mailbox("Receipts").parent.as_deref(), Some("AQMkInbox"));
    assert!(mailbox("Inbox").sort_order < mailbox("Sent Items").sort_order);
    assert!(mailbox("Sent Items").sort_order < mailbox("Receipts").sort_order);
    let lunch = core.cache().email(id, "AAMk1").unwrap().unwrap();
    assert_eq!(lunch.thread, "AAQkConv1");
    assert_eq!(lunch.mailboxes, ["AQMkInbox"]);
    assert!(!lunch.flags.seen);
    assert_eq!(lunch.from[0].email, "joe@example.com");
    assert_eq!(subject(&core, id, "AAMk2").as_deref(), Some("Invoice"));
    let first = core
        .http
        .requests()
        .into_iter()
        .find(|(key, _)| key.contains("AQMkInbox/messages/delta?$select="))
        .unwrap()
        .0;
    assert!(first.contains("&$filter=receivedDateTime%20ge%20"));
    let unread = |core: &Core<FakeServer>| {
        let mailboxes = core.cache().mailboxes(id).unwrap();
        mailboxes.iter().find(|m| m.name == "Inbox").unwrap().unread
    };
    assert_eq!(unread(&core), 1);

    let read = addons::EmailUpdate {
        mailboxes: None,
        seen: Some(true),
        flagged: None,
    };
    core.queue_update(id, "AAMk1", read).await.unwrap();

    assert_eq!(unread(&core), 0, "reading counts before the next sync");

    core.sync_account(id).await.unwrap();

    assert!(core.cache().email(id, "AAMk1").unwrap().unwrap().flags.seen);
    assert_eq!(subject(&core, id, "AAMk2"), None);
    assert!(
        core.cache()
            .sync_state(id, "Email")
            .unwrap()
            .unwrap()
            .contains("deltatoken=m4")
    );
}

/// A message to send from the Graph account.
fn graph_outgoing(draft: Option<&str>, reply_to: Option<&str>) -> addons::Outgoing {
    addons::Outgoing {
        message_id: "c3f1@example.com".to_owned(),
        from: None,
        to: vec![addons::store::Address {
            name: None,
            email: "joe@example.com".to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Re: Lunch?".to_owned(),
        text: "Noon works".to_owned(),
        reply_to_email: reply_to.map(str::to_owned),
        draft: draft.map(str::to_owned),
    }
}

const FIND_SENT: &str = "GET https://graph.microsoft.com/v1.0/me/messages?$select=id,isDraft&$filter=internetMessageId%20eq%20%27%3Cc3f1%40example.com%3E%27";

#[tokio::test]
async fn flags_and_moves_a_message_on_graph() {
    let server = graph_server()
        .route(&format!("PATCH {GRAPH}/me/messages/AAMk1"), 200, None, "{}")
        .route(
            &format!("POST {GRAPH}/me/messages/AAMk1/move"),
            201,
            None,
            r#"{"id":"AAMk1moved"}"#,
        );
    let (core, account) = graph_account(server).await;
    let mut graph = core
        .provider("stillpost.graph")
        .unwrap()
        .start(core.http.clone(), &account)
        .await
        .unwrap();

    graph
        .update(
            "AAMk1",
            &addons::EmailUpdate {
                mailboxes: Some(vec!["AQMkArchive".to_owned()]),
                seen: Some(true),
                flagged: Some(true),
            },
        )
        .await
        .unwrap();

    let keys: Vec<_> = core
        .http
        .requests()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        &keys[keys.len() - 2..],
        [
            format!("PATCH {GRAPH}/me/messages/AAMk1"),
            format!("POST {GRAPH}/me/messages/AAMk1/move")
        ]
    );
    let bodies = core.http.bodies.lock().unwrap();
    assert!(bodies[bodies.len() - 2].contains(r#""flagStatus":"flagged""#));
    assert!(bodies[bodies.len() - 2].contains(r#""isRead":true"#));
    assert!(bodies[bodies.len() - 1].contains(r#""destinationId":"AQMkArchive""#));
}

#[tokio::test]
async fn sends_a_reply_through_graph_exactly_once() {
    let server = graph_server()
        .route(FIND_SENT, 200, None, r#"{"value":[]}"#)
        .route(
            FIND_SENT,
            200,
            None,
            r#"{"value":[{"id":"AAMkSent9","isDraft":false}]}"#,
        )
        .route(
            &format!("POST {GRAPH}/me/messages/AAMk1/createReply"),
            201,
            None,
            r#"{"id":"AAMkReply","isDraft":true}"#,
        )
        .route(
            &format!("PATCH {GRAPH}/me/messages/AAMkReply"),
            200,
            None,
            "{}",
        )
        .route(
            &format!("POST {GRAPH}/me/messages/AAMkReply/send"),
            202,
            None,
            "",
        )
        .route(
            &format!("POST {GRAPH}/me/messages/AAMkOld/permanentDelete"),
            404,
            None,
            r#"{"error":{"code":"ErrorItemNotFound","message":"Not found"}}"#,
        );
    let (core, account) = graph_account(server).await;
    let mut graph = core
        .provider("stillpost.graph")
        .unwrap()
        .start(core.http.clone(), &account)
        .await
        .unwrap();
    let message = graph_outgoing(Some("AAMkOld"), Some("AAMk1"));

    graph.submit(&message).await.unwrap();
    graph.submit(&message).await.unwrap();

    let sends = core
        .http
        .requests()
        .iter()
        .filter(|(key, _)| key.ends_with("/send"))
        .count();
    assert_eq!(sends, 1, "the retry found the sent message");
    let bodies = core.http.bodies.lock().unwrap();
    let patch = bodies.iter().find(|b| b.contains("Noon works")).unwrap();
    assert!(patch.contains(r#""internetMessageId":"<c3f1@example.com>""#));
    assert!(patch.contains(r#""contentType":"text""#));
}

#[tokio::test]
async fn saves_a_draft_on_graph_and_drops_the_one_it_replaces() {
    let server = graph_server()
        .route(
            &format!("POST {GRAPH}/me/messages"),
            201,
            None,
            r#"{"id":"AAMkNew"}"#,
        )
        .route(
            &format!("POST {GRAPH}/me/messages/AAMkOld/permanentDelete"),
            204,
            None,
            "",
        );
    let (core, account) = graph_account(server).await;
    let mut graph = core
        .provider("stillpost.graph")
        .unwrap()
        .start(core.http.clone(), &account)
        .await
        .unwrap();

    let id = graph
        .save_draft(&graph_outgoing(Some("AAMkOld"), None))
        .await
        .unwrap();

    assert_eq!(id, "AAMkNew");
    assert!(
        core.http
            .requests()
            .iter()
            .any(|(key, _)| key == &format!("POST {GRAPH}/me/messages/AAMkOld/permanentDelete"))
    );
    assert!(graph.body("AAMkGone").await.unwrap().is_none());
}

#[tokio::test]
async fn an_outlook_address_leads_to_microsoft_sign_in_without_probing() {
    let core = core(FakeServer::default());

    let found = core.discover("Jane@Hotmail.de").await.unwrap();

    assert_eq!(
        found,
        [Service {
            provider: "stillpost.graph".to_owned(),
            server: GRAPH.to_owned(),
            sign_in: vec![stillpost_addon::SignIn::Browser],
            ask_identity_provider: false,
        }]
    );
    assert!(core.http.requests().is_empty());
}

#[tokio::test]
async fn signs_in_to_outlook_with_the_registered_app() {
    let token = "POST https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
    // Its own remote id: the keychain is shared, and graph_account stores a password for the usual one.
    let server = FakeServer::default()
        .route(
            &format!("GET {GRAPH}/me?$select=id,displayName,mail,userPrincipalName"),
            200,
            None,
            r#"{"id":"0e5d8c4b7a2f1e93","displayName":"Jane Doe","mail":null,"userPrincipalName":"jane@example.com"}"#,
        )
        .route(
        token,
        200,
        None,
        r#"{"token_type":"Bearer","scope":"Mail.ReadWrite Mail.Send User.Read","expires_in":3600,"access_token":"EwBo-at","refresh_token":"M.C5-rt"}"#,
    );
    let core = core(server);
    let found = core.discover("jane@outlook.com").await.unwrap();
    let nothing = OAuthProvider {
        issuer: None,
        client_id: None,
    };

    let account = core
        .add_account_with_oauth(
            &found[0].provider,
            &found[0].server,
            &nothing,
            browser_for(
                "M.C5-code",
                "05d9f99d-cf94-4861-82d3-bec4e1ad5762",
                "User.Read Mail.ReadWrite Mail.Send Calendars.ReadWrite Tasks.ReadWrite offline_access",
            ),
        )
        .await
        .unwrap();

    assert_eq!(account.name, "jane@example.com");
    assert!(account.uses("mail.store"));
    let Credentials::OAuth {
        token_endpoint,
        refresh_token,
        ..
    } = secrets::load(&account.id).unwrap()
    else {
        panic!("expected OAuth credentials");
    };
    assert_eq!(token_endpoint, &token[5..]);
    assert_eq!(refresh_token.unwrap().expose(), "M.C5-rt");
    let (me, authorization) = core.http.requests().pop().unwrap();
    assert!(me.starts_with(&format!("GET {GRAPH}/me?")));
    assert_eq!(authorization.as_deref(), Some("Bearer EwBo-at"));
}

/// What Mail Classic does on an Outlook.com account, through the add-on API only.
#[tokio::test]
async fn mail_classic_reads_flags_moves_drafts_and_sends_on_outlook() {
    let message = |id: &str| format!("{GRAPH}/me/messages/{id}");
    let server = graph_server()
        .route(&format!("PATCH {}", message("AAMk1")), 200, None, "{}")
        .route(
            &format!("POST {}/move", message("AAMk1")),
            201,
            None,
            r#"{"id":"AAMk1moved"}"#,
        )
        .route(
            &format!("POST {GRAPH}/me/messages"),
            201,
            None,
            r#"{"id":"AAMkDraft1"}"#,
        )
        .route(
            &format!("POST {GRAPH}/me/messages"),
            201,
            None,
            r#"{"id":"AAMkSend1"}"#,
        )
        .route(
            &format!("GET {GRAPH}/me/messages"),
            200,
            None,
            r#"{"value":[]}"#,
        )
        .route(
            &format!("POST {}/send", message("AAMkSend1")),
            202,
            None,
            "",
        )
        .route(
            &format!("POST {}/permanentDelete", message("AAMkDraft1")),
            204,
            None,
            "",
        );
    let (core, account) = graph_account(server).await;
    core.sync_account(&account.id).await.unwrap();
    let view = addon(r#"["mail:read", "mail:write", "mail:send"]"#);
    let call = |method: &'static str, params: serde_json::Value| {
        let (core, view) = (&core, &view);
        async move { core.addon_call(view, method, params).await.unwrap() }
    };
    let email = |id: &str| serde_json::json!({ "account": account.id.0, "email": id });

    let shown = call("mail.message", email("AAMk1")).await;
    let mut flag = email("AAMk1");
    flag["seen"] = true.into();
    flag["flagged"] = true.into();
    call("mail.update", flag).await;
    let mut archive = email("AAMk1");
    archive["mailboxes"] = serde_json::json!(["AQMkReceipts"]);
    call("mail.update", archive).await;
    let saved = call(
        "mail.saveDraft",
        serde_json::json!({ "account": account.id.0, "message": draft_message() }),
    )
    .await;
    let sent = call(
        "mail.send",
        serde_json::json!({ "account": account.id.0, "draft": saved["id"] }),
    )
    .await;

    assert!(shown.is_null(), "the recorded server has no body for it");
    assert_eq!(sent["queued"], false);
    let keys: Vec<_> = core
        .http
        .requests()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let position = |wanted: &str| {
        keys.iter()
            .position(|key| key == wanted)
            .unwrap_or_else(|| panic!("never sent {wanted}: {keys:#?}"))
    };
    let patched = position(&format!("PATCH {}", message("AAMk1")));
    let moved = position(&format!("POST {}/move", message("AAMk1")));
    let drafted = position(&format!("POST {GRAPH}/me/messages"));
    let submitted = position(&format!("POST {}/send", message("AAMkSend1")));
    let dropped = position(&format!("POST {}/permanentDelete", message("AAMkDraft1")));
    assert!(patched < moved && moved < drafted && drafted < submitted && submitted < dropped);
    assert!(core.outbox(&account.id).unwrap().is_empty());
    assert!(core.cache().drafts(&account.id).unwrap().is_empty());
    let moved = core.cache().email(&account.id, "AAMk1").unwrap().unwrap();
    assert_eq!(moved.mailboxes, ["AQMkReceipts"]);
    assert!(moved.flags.seen && moved.flags.flagged);
}

#[test]
fn the_calendar_window_spans_365_days_around_the_current_month() {
    let window = sync::calendar_window("2026-12-09T15:30:00Z".parse().unwrap());
    let date = |ms| Timestamp::from_millisecond(ms).unwrap().to_string();

    assert_eq!(date(window.start), "2026-10-02T00:00:00Z");
    assert_eq!(date(window.end), "2027-10-02T00:00:00Z");
}

/// An account whose calendars the test provider serves from its own database.
async fn calendar_account() -> (Core<FakeServer>, Account) {
    let mut core = core(FakeServer::default());
    let component = wasmtime::component::Component::new(addons::engine(), TEST_PROVIDER).unwrap();
    let manifest = "id = \"org.example.test\"\nversion = \"0.1.0\"\n\
                    provides = [\"mail.store\", \"calendar.store\"]";
    core.install(addons::Provider::load(manifest, &component, addons::Limits::PROVIDER).unwrap());
    let account = Account {
        id: AccountId("test:calendar".to_owned()),
        provider: "org.example.test".to_owned(),
        remote_id: "calendar".to_owned(),
        name: "jane@example.com".to_owned(),
        server: "https://calendar.example.com/".to_owned(),
        contracts: vec![Contract {
            name: "calendar.store".to_owned(),
            enabled: true,
        }],
    };
    let basic = Credentials::Basic {
        username: "jane".to_owned(),
        password: Secret::new(PASSWORD),
    };
    secrets::store(&account.id, &basic).unwrap();
    core.cache().upsert_account(&account).unwrap();
    (core, account)
}

#[tokio::test]
async fn creates_changes_and_removes_events_and_lists_their_occurrences() {
    let (core, account) = calendar_account().await;
    let planner = addon(r#"["calendar:read", "calendar:write"]"#);
    let call = |method: &'static str, params: serde_json::Value| {
        let (core, planner) = (&core, &planner);
        async move { core.addon_call(planner, method, params).await }
    };
    let now = Timestamp::now().as_millisecond();
    let at = |days: i64, hours: i64| {
        Timestamp::from_millisecond(now + days * 86_400_000 + hours * 3_600_000)
            .unwrap()
            .to_string()
    };
    let event = |title: &str, day: i64| {
        serde_json::json!({ "calendar": "personal", "title": title,
            "start": at(day, 0), "end": at(day, 1), "timeZone": "Europe/Berlin" })
    };
    let titles = |events: &serde_json::Value| -> Vec<String> {
        events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let month = serde_json::json!({ "from": at(0, 0), "to": at(30, 0) });

    call(
        "calendar.create",
        serde_json::json!({ "account": account.id.0, "event": event("Dentist", 1) }),
    )
    .await
    .unwrap();
    let mut standup = event("Standup", 2);
    standup["recurrence"] = serde_json::json!({ "frequency": "weekly", "count": 3 });
    let series = call(
        "calendar.create",
        serde_json::json!({ "account": account.id.0, "event": standup.clone() }),
    )
    .await
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let all = call("calendar.events", month.clone()).await.unwrap();

    assert_eq!(titles(&all), ["Dentist", "Standup", "Standup", "Standup"]);
    assert_eq!(all[1]["series"], series.as_str());
    assert_eq!(all[1]["allDay"], false);
    assert_eq!(all[1]["timeZone"], "Europe/Berlin");
    let calendars = call("calendar.calendars", serde_json::json!(null))
        .await
        .unwrap();
    assert_eq!(calendars[0]["name"], "Personal");
    assert_eq!(calendars[0]["isDefault"], true);
    assert_eq!(calendars[1]["readOnly"], true);

    let second = format!("{series}/1");
    call(
        "calendar.remove",
        serde_json::json!({ "account": account.id.0, "id": second }),
    )
    .await
    .unwrap();
    standup["title"] = "Daily standup".into();
    call(
        "calendar.update",
        serde_json::json!({ "account": account.id.0,
        "id": format!("{series}/0"), "event": standup.clone(), "scope": "series" }),
    )
    .await
    .unwrap();
    let refused = call(
        "calendar.update",
        serde_json::json!({ "account": account.id.0,
        "id": format!("{series}/2"), "event": standup }),
    )
    .await;

    assert_eq!(
        titles(&call("calendar.events", month.clone()).await.unwrap()),
        ["Dentist", "Daily standup", "Daily standup"]
    );
    assert!(matches!(refused, Err(Error::Provider(_))));

    call(
        "calendar.remove",
        serde_json::json!({ "account": account.id.0,
        "id": format!("{series}/0"), "scope": "series" }),
    )
    .await
    .unwrap();

    assert_eq!(
        titles(&call("calendar.events", month).await.unwrap()),
        ["Dentist"]
    );
}

#[tokio::test]
async fn calendars_need_their_permissions_and_a_sane_range() {
    let (core, account) = calendar_account().await;
    core.sync_account(&account.id).await.unwrap();
    let reader = addon(r#"["calendar:read"]"#);
    let year = serde_json::json!({ "from": "2026-01-01T00:00:00Z", "to": "2027-01-01T00:00:00Z" });

    let mail_only = core
        .addon_call(
            &addon(r#"["mail:read"]"#),
            "calendar.calendars",
            serde_json::json!(null),
        )
        .await;
    let read_only = core
        .addon_call(
            &reader,
            "calendar.remove",
            serde_json::json!({ "account": account.id.0, "id": "e1" }),
        )
        .await;
    let too_long = core.addon_call(&reader, "calendar.events", year).await;

    assert!(matches!(mail_only, Err(Error::NotPermitted(_))));
    assert!(matches!(read_only, Err(Error::NotPermitted(_))));
    assert!(matches!(too_long, Err(Error::InvalidParams(_))));
    assert_eq!(core.cache().calendars(&account.id).unwrap().len(), 2);
}

#[tokio::test]
async fn a_jmap_server_with_calendars_syncs_mail_and_expanded_series() {
    let host = "groupware.example.com";
    let session = session(host).replace(
        r#""accountCapabilities":{"urn:ietf:params:jmap:mail":{}}"#,
        r#""accountCapabilities":{"urn:ietf:params:jmap:mail":{},"urn:ietf:params:jmap:calendars":{}}"#,
    );
    assert!(session.contains("calendars"), "{session}");
    let mail = jmap(&[
        mailboxes("m1", &["inbox-id"]),
        query(&[]),
        emails("s1", &[]),
    ]);
    let calendars = serde_json::json!(["Calendar/get", {
        "accountId": "A13824", "state": "k1", "notFound": [],
        "list": [{ "id": "b", "name": "Calendar", "color": null, "isDefault": true,
                   "myRights": { "mayWriteOwn": true } }]
    }]);
    let probe = jmap(&[
        calendars,
        serde_json::json!(["CalendarEvent/get", {
            "accountId": "A13824", "state": "e1", "notFound": [], "list": []
        }]),
    ]);
    let events = jmap(&[serde_json::json!(["CalendarEvent/get", {
        "accountId": "A13824", "state": "e1", "notFound": [],
        "list": [{ "id": "c", "calendarIds": { "b": true }, "title": "Standup",
                   "start": "2026-01-05T10:00:00", "timeZone": "Europe/Berlin",
                   "duration": "PT15M", "recurrenceRules": [{ "frequency": "weekly" }] }]
    }])]);
    let server = FakeServer::default()
        .route(
            &format!("GET https://{host}/.well-known/jmap"),
            200,
            None,
            &session,
        )
        .route(&format!("POST https://{host}/jmap/"), 200, None, &mail)
        .route(&format!("POST https://{host}/jmap/"), 200, None, &probe)
        .route(&format!("POST https://{host}/jmap/"), 200, None, &events);
    let core = core(server);
    let account = core
        .add_account(JMAP, host, "jane", Secret::new(PASSWORD))
        .await
        .unwrap();

    let report = core.sync_account(&account.id).await.unwrap();

    assert!(account.uses("calendar.store"));
    assert_eq!(report.mailboxes, 1);
    // A weekly series across the year-long window.
    assert!((50..=54).contains(&report.events), "{}", report.events);
}

/// An Outlook event as `calendarView` returns it, times in UTC.
fn graph_event(
    id: &str,
    subject: &str,
    start: &str,
    end: &str,
    series: Option<&str>,
) -> serde_json::Value {
    let all_day = !start.contains('T');
    let at = |t: &str| {
        let t = if all_day {
            format!("{t}T00:00:00.0000000")
        } else {
            format!("{t}.0000000")
        };
        serde_json::json!({ "dateTime": t, "timeZone": "UTC" })
    };
    serde_json::json!({ "id": id, "subject": subject, "bodyPreview": "", "location": { "displayName": "" },
        "start": at(start), "end": at(end), "isAllDay": all_day,
        "showAs": if all_day { "free" } else { "busy" },
        "seriesMasterId": series, "type": if series.is_some() { "occurrence" } else { "singleInstance" } })
}

#[tokio::test]
async fn keeps_an_outlook_calendar_through_graph() {
    let view = |calendar: &str| format!("GET {GRAPH}/me/calendars/{calendar}/calendarView");
    let event = |id: &str| format!("{GRAPH}/me/events/{id}");
    let standup = graph_event(
        "AAMkOcc1",
        "Standup",
        "2026-12-14T09:00:00",
        "2026-12-14T09:15:00",
        Some("AAMkMaster"),
    );
    let master = graph_event(
        "AAMkMaster",
        "Standup",
        "2026-12-07T09:00:00",
        "2026-12-07T09:15:00",
        None,
    );
    let server = FakeServer::default()
        .route(
            &format!("GET {GRAPH}/me?$select=id,displayName,mail,userPrincipalName"),
            200,
            None,
            r#"{"id":"7c2a1b5e9d3f4a60","displayName":"Jane Doe","mail":null,"userPrincipalName":"jane@example.com"}"#,
        )
        .route(
            &format!("GET {GRAPH}/me/calendars"),
            200,
            None,
            &serde_json::json!({ "value": [
                { "id": "AAMkCal", "name": "Calendar", "hexColor": "#3555e0", "isDefaultCalendar": true, "canEdit": true },
                { "id": "AAMkBirthdays", "name": "Birthdays", "hexColor": "", "isDefaultCalendar": false, "canEdit": false }
            ] })
            .to_string(),
        )
        .route(
            &view("AAMkCal"),
            200,
            None,
            &serde_json::json!({ "value": [standup.clone()],
                "@odata.nextLink": format!("{GRAPH}/me/calendars/AAMkCal/calendarView?$skiptoken=v2") })
            .to_string(),
        )
        .route(
            &format!("GET {GRAPH}/me/calendars/AAMkCal/calendarView?$skiptoken=v2"),
            200,
            None,
            &serde_json::json!({ "value": [graph_event("AAMkHoliday", "Holiday", "2026-12-24", "2026-12-27", None)] })
                .to_string(),
        )
        .route(&view("AAMkBirthdays"), 200, None, r#"{"value":[]}"#)
        .route(&format!("POST {GRAPH}/me/calendars/AAMkCal/events"), 201, None, r#"{"id":"AAMkNew"}"#)
        .route(&format!("GET {}", event("AAMkOcc1")), 200, None, &standup.to_string())
        .route(&format!("GET {}", event("AAMkMaster")), 200, None, &master.to_string())
        .route(&format!("PATCH {}", event("AAMkMaster")), 200, None, "{}")
        .route(&format!("PATCH {}", event("AAMkOcc1")), 200, None, "{}")
        .route(&format!("DELETE {}", event("AAMkMaster")), 204, None, "");
    let (core, account) = graph_account(server).await;
    let id = &account.id;

    assert!(account.uses("calendar.store"));
    assert_eq!(core.sync_calendars(&account).await.unwrap(), 2);

    let calendars = core.cache().calendars(id).unwrap();
    assert_eq!(calendars.len(), 2);
    assert!(
        calendars
            .iter()
            .any(|c| c.name == "Birthdays" && c.read_only && c.color.is_none())
    );
    let occurrence = core.cache().event(id, "AAMkOcc1").unwrap().unwrap();
    assert_eq!(occurrence.series.as_deref(), Some("AAMkMaster"));
    assert!(
        matches!(occurrence.time, stillpost_model::EventTime::Timed { start, .. } if start.to_string() == "2026-12-14T09:00:00Z")
    );
    let holiday = core.cache().event(id, "AAMkHoliday").unwrap().unwrap();
    assert!(!holiday.busy);
    assert!(
        matches!(holiday.time, stillpost_model::EventTime::AllDay { start, end } if start.to_string() == "2026-12-24" && end.to_string() == "2026-12-27")
    );

    let planner = addon(r#"["calendar:read", "calendar:write"]"#);
    let call = |method: &'static str, params: serde_json::Value| {
        let (core, planner) = (&core, &planner);
        async move { core.addon_call(planner, method, params).await.unwrap() }
    };
    let details = serde_json::json!({ "calendar": "AAMkCal", "title": "Standup",
        "start": "2026-12-14T09:30:00Z", "end": "2026-12-14T09:45:00Z", "timeZone": "Europe/Berlin" });
    let mut weekly = details.clone();
    weekly["recurrence"] = serde_json::json!({ "frequency": "weekly", "count": 4 });
    call(
        "calendar.create",
        serde_json::json!({ "account": id.0, "event": weekly }),
    )
    .await;
    // Moving one occurrence half an hour on moves the whole series by as much.
    call(
        "calendar.update",
        serde_json::json!({ "account": id.0, "id": "AAMkOcc1", "event": details, "scope": "series" }),
    )
    .await;
    call(
        "calendar.update",
        serde_json::json!({ "account": id.0, "id": "AAMkOcc1", "event": details, "scope": "occurrence" }),
    )
    .await;
    call(
        "calendar.remove",
        serde_json::json!({ "account": id.0, "id": "AAMkOcc1", "scope": "series" }),
    )
    .await;

    let bodies: Vec<serde_json::Value> = core
        .http
        .bodies
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    let created = &bodies[0];
    assert_eq!(
        created["start"],
        serde_json::json!({ "dateTime": "2026-12-14T10:30:00", "timeZone": "Europe/Berlin" })
    );
    assert_eq!(
        created["recurrence"]["pattern"],
        serde_json::json!({ "type": "weekly", "interval": 1, "daysOfWeek": ["monday"] })
    );
    assert_eq!(created["recurrence"]["range"]["numberOfOccurrences"], 4);
    assert_eq!(
        bodies[1]["start"]["dateTime"], "2026-12-07T10:30:00",
        "the master moved by 30 minutes"
    );
    assert!(
        bodies[1].get("body").is_none(),
        "an unchanged description keeps the full body"
    );
    let writes: Vec<String> = core
        .http
        .requests()
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| !key.starts_with("GET"))
        .collect();
    assert_eq!(
        writes,
        [
            format!("POST {GRAPH}/me/calendars/AAMkCal/events"),
            format!("PATCH {}", event("AAMkMaster")),
            format!("PATCH {}", event("AAMkOcc1")),
            format!("DELETE {}", event("AAMkMaster")),
        ]
    );
}

#[tokio::test]
async fn keeps_microsoft_to_do_tasks_through_graph() {
    let lists = format!("{GRAPH}/me/todo/lists");
    let delta = format!("{lists}/AAMkTasks/tasks/delta");
    let task = |id: &str, title: &str, due: Option<&str>, status: &str| {
        serde_json::json!({ "id": id, "title": title, "status": status, "importance": "normal",
            "body": { "content": "", "contentType": "text" },
            "dueDateTime": due.map(|d| serde_json::json!({ "dateTime": d, "timeZone": "UTC" })) })
    };
    let server = FakeServer::default()
        .route(
            &format!("GET {GRAPH}/me?$select=id,displayName,mail,userPrincipalName"),
            200,
            None,
            r#"{"id":"7c2a1b5e9d3f4a60","displayName":"Jane Doe","mail":null,"userPrincipalName":"jane@example.com"}"#,
        )
        .route(
            &format!("GET {lists}"),
            200,
            None,
            &serde_json::json!({ "value": [
                { "id": "AAMkTasks", "displayName": "Tasks", "wellknownListName": "defaultList" },
                { "id": "AAMkFlagged", "displayName": "Flagged email", "wellknownListName": "flaggedEmails" }
            ] })
            .to_string(),
        )
        .route(
            &format!("GET {delta}"),
            200,
            None,
            &serde_json::json!({ "value": [
                    task("AAMkT1", "Pay rent", Some("2026-12-14T23:00:00.0000000"), "notStarted"),
                    task("AAMkT2", "Old", None, "completed")
                ],
                "@odata.deltaLink": format!("{delta}?$deltatoken=t1") })
            .to_string(),
        )
        .route(
            &format!("GET {delta}?$deltatoken=t1"),
            200,
            None,
            &serde_json::json!({ "value": [
                    task("AAMkT1", "Pay rent", Some("2026-12-14T23:00:00.0000000"), "completed"),
                    { "id": "AAMkT2", "@removed": { "reason": "deleted" } }
                ],
                "@odata.deltaLink": format!("{delta}?$deltatoken=t2") })
            .to_string(),
        )
        .route(
            &format!("GET {delta}?$deltatoken=t2"),
            200,
            None,
            &serde_json::json!({ "value": [], "@odata.deltaLink": format!("{delta}?$deltatoken=t2") })
                .to_string(),
        )
        .route(&format!("POST {lists}/AAMkTasks/tasks"), 201, None, r#"{"id":"AAMkNew"}"#)
        .route(&format!("PATCH {lists}/AAMkTasks/tasks/AAMkT1"), 200, None, "{}")
        .route(&format!("DELETE {lists}/AAMkTasks/tasks/AAMkT1"), 204, None, "");
    let (core, account) = graph_account(server).await;
    let id = &account.id;
    assert!(account.uses("tasks.store"));

    assert_eq!(core.sync_tasks(&account).await.unwrap(), 2);

    let lists_cached = core.cache().task_lists(id).unwrap();
    assert_eq!(lists_cached.len(), 1, "flagged emails are no list of tasks");
    assert!(lists_cached[0].is_default);
    let rent = core.cache().task(id, "AAMkT1").unwrap().unwrap();
    assert_eq!(
        rent.due,
        Some("2026-12-15".parse().unwrap()),
        "midnight in Berlin"
    );
    assert!(!rent.done);

    let view = addon(r#"["tasks:read", "tasks:write"]"#);
    let call = |method: &'static str, params: serde_json::Value| {
        let (core, view) = (&core, &view);
        async move { core.addon_call(view, method, params).await }
    };
    let open = call("tasks.tasks", serde_json::json!({})).await.unwrap();
    assert_eq!(open.as_array().unwrap().len(), 1, "{open}");
    assert_eq!(open[0]["due"], "2026-12-15");

    call(
        "tasks.create",
        serde_json::json!({ "account": id.0, "task": { "list": "AAMkTasks", "title": "Call Joe",
            "due": "2026-12-16", "timeZone": "Europe/Berlin" } }),
    )
    .await
    .unwrap();
    call(
        "tasks.update",
        serde_json::json!({ "account": id.0, "id": "AAMkT1", "task": { "title": "Pay rent", "done": true } }),
    )
    .await
    .unwrap();

    // Each write resyncs from the last delta link: the old task is gone, the rent is done.
    assert_eq!(core.cache().task(id, "AAMkT2").unwrap(), None);
    assert!(core.cache().task(id, "AAMkT1").unwrap().unwrap().done);
    call(
        "tasks.remove",
        serde_json::json!({ "account": id.0, "id": "AAMkT1" }),
    )
    .await
    .unwrap();
    let reader = addon(r#"["tasks:read"]"#);
    let refused = core
        .addon_call(
            &reader,
            "tasks.remove",
            serde_json::json!({ "account": id.0, "id": "AAMkT1" }),
        )
        .await;
    assert!(matches!(refused, Err(Error::NotPermitted(_))));

    let bodies: Vec<serde_json::Value> = core
        .http
        .bodies
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    assert_eq!(
        bodies[0]["dueDateTime"],
        serde_json::json!({ "dateTime": "2026-12-16T00:00:00", "timeZone": "Europe/Berlin" })
    );
    assert_eq!(bodies[1]["status"], "completed");
    assert!(
        core.http
            .requests()
            .iter()
            .any(|(key, _)| key == &format!("DELETE {lists}/AAMkTasks/tasks/AAMkT1"))
    );
}
