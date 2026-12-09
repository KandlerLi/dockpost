//! Against a real JMAP server: start one with `scripts/stalwart-test-server.sh`, then run
//! `cargo test -p stillpost-core --test stalwart -- --ignored`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use stillpost_addon::Manifest;
use stillpost_cache::Cache;
use stillpost_core::{Core, ReqwestTransport, Secret};

const SERVER: &str = "http://localhost:8080";
const USER: &str = "jane@example.com";

struct Client {
    core: Core<ReqwestTransport>,
    view: Manifest,
    account: String,
}

impl Client {
    async fn call(&self, method: &str, mut params: Value) -> Value {
        params["account"] = json!(self.account);
        self.across(method, params).await
    }

    /// A call that spans every account, such as `calendar.events`.
    async fn across(&self, method: &str, params: Value) -> Value {
        self.core
            .addon_call(&self.view, method, params)
            .await
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    async fn sync(&self) {
        let id = stillpost_model::AccountId(self.account.clone());
        self.core.sync_account(&id).await.unwrap();
    }

    async fn folder(&self, role: &str) -> String {
        let folders = self.call("mail.mailboxes", json!({})).await;
        let folder = folders
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["role"] == role);
        folder.unwrap_or_else(|| panic!("no {role} folder in {folders}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn emails(&self, mailbox: &str) -> Vec<Value> {
        let page = self
            .call("mail.emails", json!({ "mailbox": mailbox }))
            .await;
        page.as_array().unwrap().clone()
    }

    /// Syncs until `mailbox` holds an email with `subject`; delivery takes a moment.
    async fn arrival(&self, mailbox: &str, subject: &str) -> Value {
        for _ in 0..30 {
            self.sync().await;
            if let Some(email) = self
                .emails(mailbox)
                .await
                .into_iter()
                .find(|e| e["subject"] == subject)
            {
                return email;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        panic!("{subject:?} never arrived");
    }

    /// Saves a draft to `to` and sends it.
    async fn send(&self, subject: &str, text: &str, reply_to: Option<&str>) {
        let message = json!({
            "to": [{ "email": USER }], "subject": subject, "text": text, "replyToEmail": reply_to
        });
        let draft = self
            .call("mail.saveDraft", json!({ "message": message }))
            .await;
        let sent = self
            .call("mail.send", json!({ "draft": draft["id"] }))
            .await;
        assert_eq!(sent["queued"], false, "the server took it at once");
    }
}

/// Signs a fresh core in to the test account, for an add-on holding `permissions`.
async fn connect(permissions: &str) -> Client {
    keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
    let password = std::env::var("STILLPOST_STALWART_PASSWORD").unwrap_or("stillpost-test".into());
    let core = Core::new(
        Cache::open_in_memory().unwrap(),
        ReqwestTransport::new().unwrap(),
    )
    .unwrap();
    let found = core.discover(SERVER).await.expect("discovery");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0]
            .sign_in
            .contains(&stillpost_addon::SignIn::Password)
    );
    let account = core
        .add_account(
            &found[0].provider,
            &found[0].server,
            USER,
            Secret::new(password),
        )
        .await
        .expect("sign-in");
    assert!(account.contracts.iter().any(|c| c.name == "mail.store"));
    let view = Manifest::parse(&format!(
        "id = \"org.example.test\"\nversion = \"0.1.0\"\npermissions = {permissions}"
    ))
    .unwrap();
    Client {
        core,
        view,
        account: account.id.0,
    }
}

#[tokio::test]
#[ignore = "needs a JMAP server: scripts/stalwart-test-server.sh"]
async fn reads_writes_and_sends_on_a_real_server() {
    let client = connect(r#"["mail:read", "mail:write", "mail:send"]"#).await;
    client.sync().await;
    let (inbox, drafts, sent, trash) = (
        client.folder("inbox").await,
        client.folder("drafts").await,
        client.folder("sent").await,
        client.folder("trash").await,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();

    // A draft saved twice is one draft on the server.
    let message = json!({ "to": [], "subject": format!("Draft {stamp}"), "text": "first" });
    let draft = client
        .call("mail.saveDraft", json!({ "message": message }))
        .await;
    let edited = json!({ "to": [], "subject": format!("Draft {stamp}"), "text": "second" });
    client
        .call(
            "mail.saveDraft",
            json!({ "draft": draft["id"], "message": edited }),
        )
        .await;
    let local = client.call("mail.drafts", json!({})).await;
    assert_eq!(local[0]["saved"], true, "{local}");
    client.sync().await;
    let on_server: Vec<_> = client
        .emails(&drafts)
        .await
        .into_iter()
        .filter(|e| e["subject"] == format!("Draft {stamp}"))
        .collect();
    assert_eq!(on_server.len(), 1, "{on_server:?}");
    assert_eq!(on_server[0]["id"], local[0]["remoteId"]);
    client
        .call("mail.discardDraft", json!({ "draft": draft["id"] }))
        .await;

    // Sent to itself, it lands in the inbox and, sent, in the sent folder.
    let subject = format!("Hello {stamp}");
    client
        .send(&subject, "Hello from the integration test", None)
        .await;
    let received = client.arrival(&inbox, &subject).await;
    client.arrival(&sent, &subject).await;
    assert!(
        client
            .emails(&drafts)
            .await
            .iter()
            .all(|e| e["subject"] != subject)
    );

    let shown = client
        .call("mail.message", json!({ "email": received["id"] }))
        .await;
    let url = shown["url"].as_str().expect("a rendered message");
    let page = client
        .core
        .rendered(url.rsplit('/').next().unwrap())
        .unwrap();
    // clean_text escapes spaces too, so look for a single word.
    assert!(page.html.contains("integration"), "{}", page.html);

    // A reply joins the thread.
    let reply = format!("Re: {subject}");
    client.send(&reply, "Thanks", received["id"].as_str()).await;
    let answer = client.arrival(&inbox, &reply).await;
    assert_eq!(answer["thread"], received["thread"]);

    // Flags and moves reach the server.
    client
        .call(
            "mail.update",
            json!({ "email": received["id"], "flagged": true, "mailboxes": [trash] }),
        )
        .await;
    let trashed = client.arrival(&trash, &subject).await;
    assert_eq!(trashed["flags"]["flagged"], true);
    assert!(
        client
            .emails(&inbox)
            .await
            .iter()
            .all(|e| e["id"] != received["id"])
    );
}

#[tokio::test]
#[ignore = "needs a JMAP server: scripts/stalwart-test-server.sh"]
async fn keeps_a_calendar_on_a_real_server() {
    let client = connect(r#"["calendar:read", "calendar:write"]"#).await;
    client.sync().await;
    let calendars = client.across("calendar.calendars", json!({})).await;
    let calendar = calendars[0]["id"].as_str().expect("a calendar").to_owned();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let now = stillpost_model::Timestamp::now().as_millisecond();
    let at = |days: i64| {
        stillpost_model::Timestamp::from_millisecond(now + days * 86_400_000)
            .unwrap()
            .to_string()
    };
    let month = json!({ "from": at(0), "to": at(40) });
    let title = format!("Standup {stamp}");
    let series = |events: &Value| -> Vec<Value> {
        let events = events.as_array().unwrap().iter();
        events
            .filter(|e| e["title"].as_str().unwrap().ends_with(&stamp.to_string()))
            .cloned()
            .collect()
    };

    // A weekly series the server stores once comes back as its occurrences.
    let event = json!({ "calendar": calendar, "title": title, "start": at(1),
        "end": stillpost_model::Timestamp::from_millisecond(now + 86_400_000 + 900_000)
            .unwrap().to_string(),
        "timeZone": "Europe/Berlin", "recurrence": { "frequency": "weekly", "count": 4 } });
    client
        .call("calendar.create", json!({ "event": event.clone() }))
        .await;
    let found = series(&client.across("calendar.events", month.clone()).await);
    assert_eq!(found.len(), 4, "{found:?}");

    // One occurrence renamed, another removed, and the series stays.
    let mut renamed = event.clone();
    renamed["title"] = json!(format!("Retro {stamp}"));
    renamed["start"] = found[1]["start"].clone();
    renamed["end"] = found[1]["end"].clone();
    renamed.as_object_mut().unwrap().remove("recurrence");
    client
        .call(
            "calendar.update",
            json!({ "id": found[1]["id"], "event": renamed, "scope": "occurrence" }),
        )
        .await;
    client
        .call(
            "calendar.remove",
            json!({ "id": found[2]["id"], "scope": "occurrence" }),
        )
        .await;
    let changed = series(&client.across("calendar.events", month.clone()).await);
    let titles: Vec<_> = changed.iter().map(|e| e["title"].clone()).collect();
    assert_eq!(
        titles,
        [json!(title), json!(format!("Retro {stamp}")), json!(title)],
        "{changed:?}"
    );

    client
        .call(
            "calendar.remove",
            json!({ "id": found[0]["id"], "scope": "series" }),
        )
        .await;
    assert!(series(&client.across("calendar.events", month).await).is_empty());
}
