use std::collections::HashMap;
use std::sync::Once;

use super::*;

const PASSWORD: &str = "correct horse battery staple";

/// Serves canned responses by "METHOD url" and records what was sent.
#[derive(Default)]
struct FakeServer {
    routes: HashMap<String, HttpResponse>,
    log: Mutex<Vec<(String, Option<String>)>>,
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

    core.remove_account(&account.id).unwrap();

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
