use super::*;

fn account_id() -> AccountId {
    AccountId("local-1".to_owned())
}

fn cache_with_account() -> Cache {
    let mut cache = Cache::open_in_memory().unwrap();
    cache.upsert_account(&account()).unwrap();
    cache
}

fn account() -> Account {
    Account {
        id: account_id(),
        provider: "stillpost.jmap".to_owned(),
        remote_id: "A13824".to_owned(),
        name: "jane@example.com".to_owned(),
        server: "https://jmap.example.com/jmap/session".to_owned(),
        contracts: vec![contract("mail.store", true)],
    }
}

fn contract(name: &str, enabled: bool) -> Contract {
    Contract {
        name: name.to_owned(),
        enabled,
    }
}

#[test]
fn keeps_the_users_choice_of_contracts_when_an_account_signs_in_again() {
    let mut cache = cache_with_account();
    let mut again = account();
    again.contracts = vec![
        contract("calendar.store", true),
        contract("mail.store", true),
    ];
    assert!(
        cache
            .set_contract(&account_id(), "mail.store", false)
            .unwrap()
    );
    assert!(!cache.set_contract(&account_id(), "tasks", true).unwrap());

    cache.upsert_account(&again).unwrap();

    let stored = &cache.accounts().unwrap()[0];
    assert_eq!(
        stored.contracts,
        vec![
            contract("calendar.store", true),
            contract("mail.store", false)
        ]
    );
    assert!(!stored.uses("mail.store"));
}

fn email(id: &str, received_at: &str, mailboxes: &[&str]) -> Email {
    Email {
        account: account_id(),
        remote_id: id.to_owned(),
        thread: format!("t-{id}"),
        mailboxes: mailboxes.iter().map(|m| m.to_string()).collect(),
        flags: Flags {
            seen: true,
            flagged: false,
            answered: true,
            draft: false,
        },
        from: vec![Address {
            name: Some("Joe Bloggs".to_owned()),
            email: "joe@example.com".to_owned(),
        }],
        to: vec![
            Address {
                name: None,
                email: "jane@example.com".to_owned(),
            },
            Address {
                name: Some("Team".to_owned()),
                email: "team@example.com".to_owned(),
            },
        ],
        subject: format!("Subject {id}"),
        received_at: received_at.parse().unwrap(),
        preview: "Shall we meet at noon?".to_owned(),
        size: 1840,
        has_attachment: false,
    }
}

#[test]
fn migrates_an_empty_database_and_reopens_it() {
    let dir = std::env::temp_dir().join(format!("stillpost-cache-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.db");

    let cache = Cache::open(&path, &KEY).unwrap();
    assert_eq!(cache.schema_version().unwrap(), MIGRATIONS.len());
    drop(cache);
    assert_eq!(
        Cache::open(&path, &KEY).unwrap().schema_version().unwrap(),
        MIGRATIONS.len()
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn refuses_a_schema_newer_than_this_build() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();

    assert!(matches!(
        Cache::init(conn),
        Err(Error::NewerSchema { found: 99, .. })
    ));
}

#[test]
fn round_trips_accounts_and_sync_state() {
    let cache = cache_with_account();

    let accounts = cache.accounts().unwrap();
    assert_eq!(accounts[0].remote_id, "A13824");
    assert_eq!(accounts[0].server, "https://jmap.example.com/jmap/session");
    assert_eq!(cache.sync_state(&account_id(), "Email").unwrap(), None);
    cache.set_sync_state(&account_id(), "Email", "s1").unwrap();
    cache.set_sync_state(&account_id(), "Email", "s2").unwrap();
    assert_eq!(
        cache.sync_state(&account_id(), "Email").unwrap().as_deref(),
        Some("s2")
    );
}

#[test]
fn round_trips_and_updates_mailboxes() {
    let mut cache = cache_with_account();
    let mut inbox = Mailbox {
        account: account_id(),
        remote_id: "m1".to_owned(),
        name: "Inbox".to_owned(),
        parent: None,
        role: Some(Role::Inbox),
        sort_order: 1,
        total: 10,
        unread: 3,
    };
    let projects = Mailbox {
        remote_id: "m2".to_owned(),
        name: "Projects".to_owned(),
        parent: Some("m1".to_owned()),
        role: None,
        sort_order: 2,
        ..inbox.clone()
    };
    cache
        .upsert_mailboxes(&[inbox.clone(), projects.clone()])
        .unwrap();
    inbox.unread = 0;
    cache
        .upsert_mailboxes(std::slice::from_ref(&inbox))
        .unwrap();

    assert_eq!(cache.mailboxes(&account_id()).unwrap(), [inbox, projects]);
    cache
        .remove_mailboxes(&account_id(), &["m2".to_owned()])
        .unwrap();
    assert_eq!(cache.mailboxes(&account_id()).unwrap().len(), 1);
}

#[test]
fn round_trips_emails_and_pages_a_mailbox_newest_first() {
    let mut cache = cache_with_account();
    let older = email("e1", "2026-12-07T08:00:00Z", &["m1"]);
    let newer = email("e2", "2026-12-08T09:30:00Z", &["m1", "m2"]);
    let elsewhere = email("e3", "2026-12-08T10:00:00Z", &["m2"]);
    cache
        .upsert_emails(&[older.clone(), newer.clone(), elsewhere])
        .unwrap();

    assert_eq!(
        cache.email(&account_id(), "e2").unwrap(),
        Some(newer.clone())
    );
    assert_eq!(
        cache.emails_in_mailbox(&account_id(), "m1", 0, 50).unwrap(),
        [newer.clone(), older.clone()]
    );
    assert_eq!(
        cache.emails_in_mailbox(&account_id(), "m1", 1, 50).unwrap(),
        [older]
    );
    assert_eq!(cache.email(&account_id(), "missing").unwrap(), None);
}

#[test]
fn an_update_replaces_flags_mailboxes_and_addresses() {
    let mut cache = cache_with_account();
    let mut e = email("e1", "2026-12-08T09:30:00Z", &["m1"]);
    cache.upsert_emails(std::slice::from_ref(&e)).unwrap();

    e.flags.flagged = true;
    e.mailboxes = vec!["m9".to_owned()];
    e.to.truncate(1);
    cache.upsert_emails(std::slice::from_ref(&e)).unwrap();

    assert_eq!(cache.email(&account_id(), "e1").unwrap(), Some(e));
    assert!(
        cache
            .emails_in_mailbox(&account_id(), "m1", 0, 50)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn round_trips_attachments_and_threads() {
    let mut cache = cache_with_account();
    cache
        .upsert_emails(&[email("e1", "2026-12-08T09:30:00Z", &["m1"])])
        .unwrap();
    let attachments = [
        Attachment {
            remote_id: "b1".to_owned(),
            name: Some("report.pdf".to_owned()),
            media_type: "application/pdf".to_owned(),
            size: 52_000,
            inline: false,
        },
        Attachment {
            remote_id: "b2".to_owned(),
            name: None,
            media_type: "image/png".to_owned(),
            size: 2048,
            inline: true,
        },
    ];
    cache
        .set_attachments(&account_id(), "e1", &attachments)
        .unwrap();
    let thread = Thread {
        account: account_id(),
        remote_id: "t1".to_owned(),
        emails: vec!["e1".to_owned(), "e0".to_owned()],
    };
    cache.upsert_thread(&thread).unwrap();

    assert_eq!(cache.attachments(&account_id(), "e1").unwrap(), attachments);
    assert_eq!(cache.thread(&account_id(), "t1").unwrap(), Some(thread));
    cache
        .upsert_thread(&Thread {
            account: account_id(),
            remote_id: "t1".to_owned(),
            emails: Vec::new(),
        })
        .unwrap();
    assert_eq!(cache.thread(&account_id(), "t1").unwrap(), None);
}

#[test]
fn removing_an_email_or_account_removes_what_belongs_to_it() {
    let mut cache = cache_with_account();
    cache
        .upsert_emails(&[
            email("e1", "2026-12-08T09:30:00Z", &["m1"]),
            email("e2", "2026-12-08T09:31:00Z", &["m1"]),
        ])
        .unwrap();
    cache
        .set_attachments(
            &account_id(),
            "e1",
            &[Attachment {
                remote_id: "b1".to_owned(),
                name: None,
                media_type: "text/plain".to_owned(),
                size: 1,
                inline: false,
            }],
        )
        .unwrap();
    cache.set_sync_state(&account_id(), "Email", "s1").unwrap();

    cache
        .remove_emails(&account_id(), &["e1".to_owned()])
        .unwrap();
    assert!(cache.attachments(&account_id(), "e1").unwrap().is_empty());
    assert_eq!(
        cache
            .emails_in_mailbox(&account_id(), "m1", 0, 50)
            .unwrap()
            .len(),
        1
    );

    cache.remove_account(&account_id()).unwrap();
    assert!(cache.accounts().unwrap().is_empty());
    assert_eq!(cache.email(&account_id(), "e2").unwrap(), None);
    assert_eq!(cache.sync_state(&account_id(), "Email").unwrap(), None);
    let leftover: i64 = cache
        .conn
        .query_row(
            "SELECT (SELECT count(*) FROM email_mailbox) + (SELECT count(*) FROM email_address)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(leftover, 0);
}

#[test]
fn upgrades_a_cache_from_schema_version_1() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(MIGRATIONS[0]).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    conn.execute(
        "INSERT INTO account (id, provider, remote_id, name) VALUES ('a', 'jmap', 'r', 'n')",
        [],
    )
    .unwrap();

    let cache = Cache::init(conn).unwrap();

    assert_eq!(cache.schema_version().unwrap(), MIGRATIONS.len());
    let upgraded = &cache.accounts().unwrap()[0];
    assert_eq!(upgraded.server, "");
    assert_eq!(upgraded.provider, "stillpost.jmap");
    assert!(upgraded.uses("mail.store"));
}

#[test]
fn removes_all_emails_of_an_account_only() {
    let mut cache = cache_with_account();
    cache
        .upsert_emails(&[email("e1", "2026-12-08T09:30:00Z", &["m1"])])
        .unwrap();

    cache.remove_all_emails(&account_id()).unwrap();
    cache
        .remove_all_emails(&AccountId("other".to_owned()))
        .unwrap();

    assert_eq!(cache.email(&account_id(), "e1").unwrap(), None);
    assert_eq!(cache.accounts().unwrap().len(), 1);
}

#[test]
fn remembers_senders_allowed_remote_content_until_the_account_goes() {
    let cache = cache_with_account();
    assert!(
        !cache
            .remote_content_allowed(&account_id(), "joe@example.com")
            .unwrap()
    );

    cache
        .allow_remote_content(&account_id(), "joe@example.com")
        .unwrap();
    cache
        .allow_remote_content(&account_id(), "joe@example.com")
        .unwrap();

    assert!(
        cache
            .remote_content_allowed(&account_id(), "Joe@Example.com")
            .unwrap()
    );
    assert!(
        !cache
            .remote_content_allowed(&account_id(), "bob@example.com")
            .unwrap()
    );
    cache.remove_account(&account_id()).unwrap();
    assert!(
        !cache
            .remote_content_allowed(&account_id(), "joe@example.com")
            .unwrap()
    );
}

#[test]
fn keeps_each_add_on_s_values_apart() {
    let cache = Cache::open_in_memory().unwrap();

    cache
        .set_addon_value("org.example.a", "k", Some("1"))
        .unwrap();
    cache
        .set_addon_value("org.example.a", "k", Some("[2]"))
        .unwrap();
    cache
        .set_addon_value("org.example.b", "k", Some("3"))
        .unwrap();

    assert_eq!(
        cache.addon_value("org.example.a", "k").unwrap().as_deref(),
        Some("[2]")
    );
    assert_eq!(cache.addon_usage("org.example.a").unwrap(), (1, 3));
    cache.set_addon_value("org.example.a", "k", None).unwrap();
    assert_eq!(cache.addon_value("org.example.a", "k").unwrap(), None);
    assert_eq!(
        cache.addon_value("org.example.b", "k").unwrap().as_deref(),
        Some("3")
    );
}

#[test]
fn keeps_drafts_and_knows_when_the_server_copy_is_current() {
    let cache = cache_with_account();
    let draft = Draft {
        id: "d1".to_owned(),
        account: account_id(),
        message: "{}".to_owned(),
        remote_id: None,
        saved: false,
        updated_at_ms: 1,
    };
    cache.put_draft(&draft).unwrap();
    cache
        .put_draft(&Draft {
            updated_at_ms: 2,
            ..draft.clone()
        })
        .unwrap();

    cache.draft_saved(&account_id(), "d1", 1, "stale").unwrap();
    let edited = cache.draft(&account_id(), "d1").unwrap().unwrap();
    cache.draft_saved(&account_id(), "d1", 2, "m2").unwrap();
    let saved = cache.draft(&account_id(), "d1").unwrap().unwrap();

    assert!(!edited.saved);
    assert!(saved.saved);
    assert_eq!(saved.remote_id.as_deref(), Some("m2"));
    cache.remove_draft(&account_id(), "d1").unwrap();
    assert!(cache.drafts(&account_id()).unwrap().is_empty());
}

#[test]
fn replays_the_outbox_in_order_and_parks_refused_entries() {
    let cache = cache_with_account();
    let first = cache.enqueue(&account_id(), "update", "1").unwrap();
    let second = cache.enqueue(&account_id(), "send", "2").unwrap();

    cache.attempt_failed(second, "refused", true).unwrap();
    cache.dequeue(first).unwrap();
    let parked = cache.outbox(&account_id()).unwrap();
    cache.retry(second).unwrap();

    assert_eq!(parked.len(), 1);
    assert!(parked[0].failed);
    assert_eq!(
        (parked[0].attempts, parked[0].error.as_deref()),
        (1, Some("refused"))
    );
    assert!(!cache.outbox(&account_id()).unwrap()[0].failed);
}

const KEY: [u8; 32] = [7; 32];

fn temp_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("stillpost-cache-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.db");
    remove(&path).unwrap();
    path
}

fn file_contains(path: &Path, needle: &str) -> bool {
    let bytes = std::fs::read(path).unwrap();
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn the_cache_file_is_unreadable_without_its_key() {
    let path = temp_path("encrypted");
    let mut cache = Cache::open(&path, &KEY).unwrap();
    cache.upsert_account(&account()).unwrap();
    cache
        .conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    drop(cache);

    assert!(!file_contains(&path, "jane@example.com"));
    assert!(readable(Connection::open(&path).unwrap()).is_err());
    assert_eq!(
        Cache::open(&path, &KEY).unwrap().accounts().unwrap(),
        [account()]
    );
}

#[test]
fn a_plain_cache_is_encrypted_and_keeps_its_contents() {
    let path = temp_path("plain");
    let mut plain = Cache::init(Connection::open(&path).unwrap()).unwrap();
    plain.upsert_account(&account()).unwrap();
    drop(plain);
    assert!(file_contains(&path, "jane@example.com"));

    let cache = Cache::open(&path, &KEY).unwrap();

    assert_eq!(cache.accounts().unwrap(), [account()]);
    assert_eq!(cache.schema_version().unwrap(), MIGRATIONS.len());
    drop(cache);
    assert!(!file_contains(&path, "jane@example.com"));
}

#[test]
fn a_lost_key_starts_an_empty_cache() {
    let path = temp_path("lost");
    let mut cache = Cache::open(&path, &KEY).unwrap();
    cache.upsert_account(&account()).unwrap();
    drop(cache);

    let cache = Cache::open(&path, &[8; 32]).unwrap();

    assert!(cache.accounts().unwrap().is_empty());
    assert_eq!(cache.schema_version().unwrap(), MIGRATIONS.len());
}

fn calendar(id: &str) -> Calendar {
    Calendar {
        account: account_id(),
        remote_id: id.to_owned(),
        name: id.to_owned(),
        color: None,
        is_default: id == "personal",
        read_only: false,
    }
}

fn event(id: &str, calendar: &str, time: EventTime) -> Event {
    Event {
        account: account_id(),
        remote_id: id.to_owned(),
        calendar: calendar.to_owned(),
        series: None,
        title: id.to_owned(),
        location: String::new(),
        description: String::new(),
        time,
        time_zone: None,
        busy: true,
    }
}

#[test]
fn keeps_all_day_events_by_date_and_drops_the_events_of_a_removed_calendar() {
    let mut cache = cache_with_account();
    let day = |text: &str| text.parse::<Date>().unwrap();
    let at = |text: &str| text.parse::<Timestamp>().unwrap();
    let holiday = EventTime::AllDay {
        start: day("2026-12-24"),
        end: day("2026-12-27"),
    };
    let meeting = EventTime::Timed {
        start: at("2026-12-23T09:00:00Z"),
        end: at("2026-12-23T10:00:00Z"),
    };
    cache
        .replace_calendars(&account_id(), &[calendar("personal"), calendar("work")])
        .unwrap();
    cache
        .upsert_events(&[
            event("holiday", "personal", holiday),
            event("meeting", "work", meeting),
        ])
        .unwrap();

    let christmas = cache
        .events_between(
            &account_id(),
            at("2026-12-26T00:00:00+01:00"),
            at("2026-12-27T00:00:00+01:00"),
        )
        .unwrap();
    cache
        .replace_calendars(&account_id(), &[calendar("personal")])
        .unwrap();

    assert_eq!(christmas.len(), 1);
    assert_eq!(christmas[0].time, holiday);
    assert_eq!(cache.calendars(&account_id()).unwrap().len(), 1);
    assert_eq!(cache.event(&account_id(), "meeting").unwrap(), None);
    assert!(cache.event(&account_id(), "holiday").unwrap().is_some());
}

fn task(id: &str, list: &str, due: Option<&str>, done: bool) -> Task {
    Task {
        account: account_id(),
        remote_id: id.to_owned(),
        list: list.to_owned(),
        title: id.to_owned(),
        notes: String::new(),
        due: due.map(|d| d.parse().unwrap()),
        done,
        important: false,
    }
}

#[test]
fn lists_open_tasks_by_due_day_and_drops_the_tasks_of_a_removed_list() {
    let mut cache = cache_with_account();
    let list = |id: &str| TaskList {
        account: account_id(),
        remote_id: id.to_owned(),
        name: id.to_owned(),
        is_default: id == "tasks",
    };
    cache
        .replace_task_lists(&account_id(), &[list("tasks"), list("groceries")])
        .unwrap();
    cache
        .upsert_tasks(&[
            task("later", "tasks", None, false),
            task("tomorrow", "tasks", Some("2026-12-15"), false),
            task("today", "tasks", Some("2026-12-14"), false),
            task("done", "tasks", Some("2026-12-01"), true),
            task("milk", "groceries", None, false),
        ])
        .unwrap();

    let open: Vec<_> = cache
        .tasks(&account_id(), false)
        .unwrap()
        .into_iter()
        .map(|t| t.remote_id)
        .collect();
    cache
        .replace_task_lists(&account_id(), &[list("tasks")])
        .unwrap();

    assert_eq!(open, ["today", "tomorrow", "later", "milk"]);
    assert_eq!(cache.tasks(&account_id(), true).unwrap().len(), 4);
    assert_eq!(cache.task(&account_id(), "milk").unwrap(), None);
    assert_eq!(
        cache.task(&account_id(), "today").unwrap().unwrap().due,
        Some("2026-12-14".parse().unwrap())
    );
}
