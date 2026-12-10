# Architecture

Stillpost is an open-source, cross-platform mail client with a deliberately
small core: everything a user sees, including the mail view itself, is an
add-on that can be disabled, removed or replaced. Out of the box it is a
lightweight, focused mail client; users extend it as far as they want.

This document is a draft. Until 1.0, every contract described here may change.

## Goals

- Runs natively on Windows, macOS and Linux.
- Supports JMAP servers (first target: Stalwart) and personal Microsoft
  accounts (Outlook.com) from v1.
- Every feature beyond the core is an add-on: mail view, calendar, tasks,
  contacts, themes, providers.
- Third parties can build and publish add-ons, including a complete
  replacement for the default mail view.
- Secure by default: hostile mail and untrusted add-ons are the expected case,
  not the edge case.
- A calm, focused interface: as much as necessary, as little as possible.

**Non-goals (for now)**

- Microsoft 365 work/school accounts (tenant admin consent) and Exchange
  on-premises.
- Generic IMAP/SMTP providers. The provider model allows adding them later.
- Mobile apps.
- Feature parity with Thunderbird or Outlook.

## Design principles

The interface puts one thing in focus at a time; everything else steps back
until it is needed.

1. **One thing at a time.** The open message is the centre. Sidebars and
   add-on rails recede or collapse; a focus mode hides everything but the
   message.
2. **Content over chrome.** No icon toolbars. Rare actions live in a command
   palette (Ctrl/Cmd K); frequent ones get keyboard shortcuts.
3. **Keyboard first, mouse equal.** Every action is reachable without a mouse.
4. **Motion with a purpose.** Animation explains where something comes from
   or goes to (an archived message slides out, a panel slides in). 150–250 ms,
   never blocking, and fully disabled under `prefers-reduced-motion`.
5. **Calm visuals.** Few colours, one accent, generous whitespace, light and
   dark themes.
6. **As much as necessary, as little as possible.** Every element must answer:
   would anyone miss it if it were gone?

**What this means for add-ons**

- **Design tokens** (colours, spacing, type, motion durations) are CSS
  variables owned by the core. Add-ons inherit them, also inside their
  sandbox, so light and dark mode work everywhere.
- **A small component library** in the SDK: list, button, input, panel,
  dialog, toast, segmented control.
- **Fixed docking points, no free placement.** Add-ons contribute only to
  defined places: a rail entry, a full view, commands, actions on a message, a
  settings page, widgets. No add-on can add a toolbar to the window.
- **Themes are a slot.** The default stays plain; users who want more install
  a theme add-on.

## Overview

The client is a microkernel: a small trusted core in Rust, inside a Tauri
shell, hosts sandboxed add-ons that talk to it only through versioned
contracts. The core holds every secret and every privileged capability;
add-ons hold none.

```mermaid
flowchart TB
    subgraph addons["Add-ons (sandboxed, replaceable)"]
        views["Views (slots)<br/>mail.view, theme"]
        modules["Modules<br/>calendar, tasks, contacts"]
        providers["Providers<br/>JMAP, Microsoft Graph"]
    end
    contracts["Contracts (versioned)<br/>mail.store · calendar.store · tasks.store · events · docking points"]
    subgraph core["Core (Rust, trusted)"]
        shell[Shell]
        host[Add-on host]
        perms[Permissions]
        secrets[Accounts and secrets]
        storage[Storage]
        sync[Sync scheduler]
        bus[Event bus]
        notify[Notifications]
    end
    keychain[(OS keychain)]
    cache[(SQLite cache)]
    servers[(Mail servers, HTTPS)]

    views --> contracts
    modules --> contracts
    providers --> contracts
    contracts --> core
    secrets --> keychain
    storage --> cache
    secrets --> servers
```

Providers reach the servers only through the core, which attaches the token;
no add-on touches the keychain, the cache file or the network directly.

**Technology**

- **Shell:** Tauri 2: a native window on all three platforms, about 10 MB per
  binary, signed auto-updates.
- **Core:** Rust: protocols, sync, storage, add-on host, permission checks.
- **UI:** TypeScript and Svelte for the shell and the default add-ons
  ([ADR 2](decisions/0002-svelte-for-the-shell-ui.md)); third-party add-on
  UIs are web bundles in any framework.
- **Add-on logic:** WebAssembly components in wasmtime, with contracts as WIT
  interfaces ([ADR 3](decisions/0003-wasmtime-component-model-for-add-on-logic.md)),
  so providers and background logic run identically on every platform and in
  a sandbox.
- **Storage:** SQLite, encrypted with SQLCipher.

**Core services**

| Service | Responsibility |
| --- | --- |
| Shell | Window, rail, docking points, command palette, theme tokens |
| Add-on host | Loads, sandboxes, starts and stops add-ons; enforces manifests |
| Permissions | Checks every add-on call against its granted permissions |
| Accounts & secrets | OAuth/PKCE flows, tokens in the OS keychain, authenticated HTTP on behalf of providers |
| Storage | Per-add-on SQLite schemas and migrations, shared mail/calendar/task cache |
| Sync scheduler | Runs provider sync jobs, push channels, the outbox queue |
| Event bus | Typed events between add-ons (for example `mail.create-task`) without direct dependencies |
| Notifications | Native OS notifications and tray |

The core ships with no feature UI of its own. A default bundle (Mail Classic,
JMAP provider, Outlook provider) is installed on first run.

## Add-on model

Add-ons never depend on each other, only on contracts; that is what makes any
of them, including the mail view, replaceable. The default add-ons use only
the public API, so whatever they can do, a third-party add-on can do too.

### Contracts and slots

- A **contract** is a versioned interface (semver), for example
  `mail.store ^1`, `calendar.store ^1`, `tasks.store ^1`.
- **Providers** implement data contracts (`mail.store`, `calendar.store`, …)
  for one backend.
- **Modules** consume data contracts and contribute UI (mail, calendar,
  tasks).
- A **slot** is a place exactly one add-on fills: `mail.view` (the mail UI)
  and `theme`. Swapping the add-on in a slot keeps all data, accounts and
  cache.
- Capabilities connect both sides: a module that requires `tasks`
  automatically shows data from every provider that offers `tasks`.
- Until 1.0 all contracts are `0.x` and may change.

### Accounts

An account is a sign-in served by a provider add-on
([ADR 4](decisions/0004-accounts-are-sign-ins-served-by-provider-add-ons.md)):

- Setup starts from an address or a chosen service; the core asks the
  installed providers which of them can serve it.
- The provider declares in its manifest which fields to ask for and which
  sign-in flow the core runs. Credentials stay in the core.
- After sign-in the provider reports the contracts the account offers (mail,
  calendars, contacts, or its own), and the user picks which to use.
- Add-ons for services other than mail sign in the same way and appear in the
  same account list.

How it works today: a provider contributes `[contributes.account]` with its
`discovery` methods and `sign-in` flows:

```toml
[contributes.account]
discovery = ["jmap"]                # look for /.well-known/jmap on the domain, mail. and jmap.
sign-in   = ["browser", "password"] # OAuth in the system browser, or an (app) password
```

The core probes without credentials and offers only the flows the server
supports: the browser when it publishes OAuth metadata. When nothing answers,
the user enters the server's address and the provider to use.

A provider for a hosted service names its domains, its server and its
identity provider instead, so the core probes nothing and asks for nothing:

```toml
[contributes.account]
discovery = ["domains"]
domains   = ["outlook.com", "hotmail.com"]
server    = "https://graph.microsoft.com/v1.0"
sign-in   = ["browser"]

[contributes.account.oauth]
authorization-endpoint = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize"
token-endpoint         = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token"
client-id              = "…"   # the app registered for Stillpost
scopes                 = [
    "User.Read", "Mail.ReadWrite", "Mail.Send", "Calendars.ReadWrite", "Tasks.ReadWrite",
    "offline_access",
]
```

The core runs the sign-in flow and holds the credentials. Then it calls the
provider's `account.sign-in` (`wit/provider.wit`), which every provider exports;
the core adds the credentials to the provider's requests to that origin. The
provider answers with the account's ID, name, the URL to serve it from and
the contracts it offers. JMAP reads these from the account's capabilities.
An account that offers nothing is turned down. Only providers of
`mail.store` export `mail-store` as well. Users switch each contract on or off in
the account list; mail syncs only while `mail.store` is on.

### Manifest

Every add-on declares itself in `addon.toml`; `crates/stillpost-addon` parses
and validates it.

```toml
id          = "org.example.inbox-zero"
version     = "0.3.0"
provides    = ["mail.view"]
requires    = ["mail.store ^1"]
permissions = ["mail:read", "mail:write", "notifications"]
network     = []            # allowed hosts; empty = none
languages   = ["en", "de"]  # English required for views

[contributes]
rail     = { icon = "inbox.svg", title = "Inbox Zero" }
commands = ["snooze", "archive-all"]
settings = "settings.json"
```

### Languages

The user picks one language in the general settings; by default it is the
system's. Every add-on ships its strings per language and must include
English, which the manifest check enforces. When an add-on lacks the chosen
language, it falls back to the base language (`de` for `de-AT`), then to
English. The shell hands the language to each view on connect and when it
changes, as it does the design tokens, and views format dates and numbers
with it. The shell keeps the choice in its own storage. Views get it in the
`connect` message and in `language` events, and the SDK's `translate()`
looks strings up with English as the fallback, including plural forms.
Every error the core sends carries a stable `code` (such as `unreachable` or
`not-permitted`), the `values` its message names, and the English `message`.
The SDK rejects with a `StillpostError` holding all three, and `errorText()`
shows the catalog's `error.<code>` string, or the English message for a code
the add-on does not translate. A `detail` value comes from a lower layer, such
as the server's own reason, and stays as the server wrote it.

### Docking points

| Docking point | What an add-on contributes |
| --- | --- |
| Rail entry | Icon and full view (calendar, tasks) |
| Slot | The mail view or the theme |
| Commands | Entries in the command palette, optional shortcut |
| Message actions | Buttons on an open message (for example "Create task") |
| Widgets | Small cards in defined places (for example today's events) |
| Settings page | One page in the settings |

### Lifecycle

Disabling hides an add-on and stops its work; uninstalling removes its code
and, if the user chooses, its local data.

| | Disable | Uninstall |
| --- | --- | --- |
| UI | Hidden | Removed |
| Sync and background work | Stopped | Removed |
| Code | Kept on disk | Deleted |
| Local data (cache, settings) | Kept; re-enabling is instant | User chooses: keep or delete |
| Coming back | One click | Reinstall from Available or the registry |

- Account data never belongs to an add-on. Uninstalling deletes only the
  add-on's local cache and settings, never anything on the server.
- A provider add-on can only be removed when no account uses it; otherwise
  the app asks whether to remove the account too.
- The mail view slot can be swapped but never left empty.

### Sandbox

- **UI** runs in a sandboxed iframe (no same-origin, strict CSP) and talks to
  the core over typed RPC through the SDK (`@stillpost/sdk`).
- **Logic** runs as WebAssembly with no ambient access: no filesystem, no
  sockets. Network goes through the core, limited to the hosts in the
  manifest.
- Add-ons never see tokens or passwords. Providers receive authenticated HTTP
  from the core.

**How views are isolated.** The app serves each add-on's files under its own
scheme (`stillpost-addon:`), with a CSP that allows only that add-on's files,
no network and embedding only by the shell. The shell loads a view in an
iframe with `sandbox="allow-scripts"`, so it has an opaque origin: no access
to the shell, its storage or Tauri's IPC, which is injected into the shell's
frame only. The view announces itself, and the shell answers once with a
MessagePort; a second announcement means the frame navigated, and the view is
stopped. Calls over the port go to the core as `addon_call`, which checks
them against the add-on's manifest (`mail.accounts` needs `mail:read`). The
shell sends the design tokens on connect and on every theme change. Calls
named `shell.*` stay in the shell. `shell.commands` puts up to 50 plain-text
entries in the command palette, and running one sends the view a `command`
event. `shell.palette` opens the palette. The SDK sends it on Ctrl/Cmd K,
because key presses inside a view's frame never reach the shell. A view has
no `localStorage` of its own (its origin is opaque), so the core keeps its
settings: `storage.get` and `storage.set` need no permission and see only
the calling add-on's keys, up to 1000 keys and 1 MiB per add-on. Built-in views
run the same way; a faster path into the shell's DOM was measured and declined
([ADR 6](decisions/0006-every-add-on-view-runs-in-an-iframe.md)).

**How views work together.** A view never imports another add-on. Its
manifest declares what it does with data from others, as
`[[contributes.actions]]` entries with an `id`, a `title`, `titles` by
language and the kind it `accepts` (today only `email`). `actions.list`
returns the other views' actions for a kind, titled in the user's language;
`actions.invoke` checks the target, the kind's shape and a 64 KB limit, shows
the target view and hands it an `action` event, held until its frame
connects. Neither needs a permission: the caller sends only what it already
holds, and the target saves nothing until the user confirms its form. Mail
Classic offers the calendar's "Create event" and the tasks view's "Create
task" this way.

**How components are isolated.** Contracts are WIT interfaces in `wit/`. A
provider component is linked against exactly three things: the core's `http`
and `database` interfaces and the WASI basics Rust's standard library needs
(clocks, random, standard streams, with an empty context). Filesystem and socket interfaces
are not linked at all, so a component that imports them does not load.
`http` lets a provider reach the origin of the account it serves, with the
account's credentials attached by the core, and the hosts in its manifest,
without them; everything else is refused, and only HTTPS is allowed outside
loopback. When the server rejects a token, the core renews it and retries
once. `database` is the add-on's own SQLite file, `addons/<id>.db` next to
the cache and encrypted with the cache's key. The add-on sends SQL, but the
core denies `ATTACH`, pragmas and SQLCipher's functions, so it reaches no
other database and changes no setting. Each database holds at most 100 MiB,
each statement runs at most five seconds, and a query returns at most 10,000
rows. The host reads the manifest before loading: every provider is asked to
sign in, and only one that provides `mail.store` is asked for mail. Each call into a component is bounded: a
computing budget (wasmtime fuel, which waiting on the network does not use),
a memory limit, a wall-clock limit, and a size limit on responses passed to
it. A component that exceeds one is stopped and the error reported; the
account's next sync starts a fresh instance.

### Distribution

Today an add-on is installed from a package file (a zip archive with
`addon.toml`, a view's files, a provider's `component.wasm` and its author's
`signature.minisig`, verified against the manifest's `key`; see ADR 7).
`stillpost-addon` reads it before anything is stored: at most 32 MiB, 64 MiB
unpacked (counted while reading, not taken from the archive), 1000 files, no
absolute or `..` paths, no links, and the files the manifest's contracts need.
The app keeps the archive as `addons/packages/<id>.zip` in its data directory
and reads it again at every start, so nothing unpacked lies on disk; a view's
files are served from memory. A provider's component is compiled on install and
joins the built-in providers without a restart. Uninstalling removes the
archive, the add-on's settings and its database (`addons/<id>.db`); a provider
that accounts still use is refused. Planned:

- A registry as a Git repository: a JSON index updated by pull request; the
  app installs from it.
- Add-ons are signed by their authors, and the registry pins each add-on's
  key ([ADR 7](decisions/0007-authors-sign-add-ons-and-the-registry-pins-their-keys.md)).
  The app shows requested permissions before install.
- An update that requests new permissions needs the user's consent again;
  until then the old version keeps running.
- A "verified" badge for reviewed add-ons; review is not required to publish.
- Stillpost is licensed under MPL-2.0 ([ADR 1](decisions/0001-licence-mpl-2.0.md)).
  Add-ons talk to it only through its contracts, so they may use any licence.

## Providers

v1 ships two providers: JMAP for Stalwart and Microsoft Graph for personal
Outlook accounts. Both are JSON over HTTPS, so neither needs IMAP or SMTP.
Tasks on a JMAP server come over CalDAV on the same origin
([ADR 8](decisions/0008-tasks-on-jmap-servers-come-over-caldav-in-the-jmap-provider.md)).

| | JMAP (Stalwart) | Microsoft Graph (Outlook.com) |
| --- | --- | --- |
| Capabilities | mail, calendar, contacts (calendar and contacts depend on the server version), tasks over CalDAV | mail, calendar, tasks (Microsoft To Do), contacts |
| Sign-in | OIDC via the server's identity provider, or app password | OAuth 2.0 + PKCE, public client, `consumers` authority |
| Discovery | `/.well-known/jmap` session object | Fixed endpoints |
| Incremental sync | `Foo/changes` with state strings | Delta queries |
| Push | EventSource (`eventSourceUrl`) | Polling with delta; webhooks need a public endpoint and are not used |
| Threads | Native `Thread` objects | `conversationId` only |
| Sending | `Email/set` + `EmailSubmission/set` | `sendMail` or draft + `send` |

**Outlook setup.** The project registers one app in Microsoft Entra ID for
personal Microsoft accounts, as a public client with a loopback redirect;
[outlook.md](outlook.md) describes the registration. Personal accounts need no admin consent. EWS is
not used; Microsoft is retiring it in Exchange Online.

**How the Graph provider maps mail.** `crates/stillpost-graph-provider`
serves an account from the API root (`https://graph.microsoft.com/v1.0`):

- Folders come from `mailFolders/delta`, listed in full on every sync; roles
  from the well-known folder names (`inbox`, `sentitems`, …) in one `$batch`.
- Messages come from each folder's `messages/delta`. The first round reaches
  90 days back; the emails sync state holds each folder's next delta link.
  Moving a message gives it a new ID, which the delta reports as a removal
  and an addition.
- Replies start from `createReply`, so Graph sets `In-Reply-To` and
  `References`. Sending is idempotent by `internetMessageId`, as with JMAP.
- Graph's v1.0 API reports neither a message's size nor whether it was
  answered, so both stay empty.
- Calendars come from `/me/calendars`, events from each calendar's
  `calendarView` over the sync window, which expands series on the server;
  every sync fetches the window in full. Changing one occurrence patches it
  (Graph turns it into an exception); changing the series patches its master,
  moved by as much as the occurrence was. Graph names Windows time zones, so
  events carry none; new events are written in their IANA zone.
- Task lists come from `/me/todo/lists` (without the flagged-email list),
  tasks from each list's `tasks/delta`; the tasks sync state holds each list's
  next delta link. To Do keeps a due day as midnight in the user's zone and
  reports it in UTC, so the provider reads the nearest midnight as the day.

**Unified data model.** The core defines one model that both providers map
to, so modules never see provider differences:

- `Account`, `Mailbox` (folder or label, with a role such as inbox, sent,
  archive), `Thread`, `Email`, `Attachment`
- `Calendar`, `Event`: one event per occurrence, expanded by the server or,
  where it does not, by the provider, within a year-long window around today,
  with the ID of its series
  ([ADR 5](decisions/0005-calendar-events-sync-as-occurrences-in-a-window.md));
  providers serve them through `calendar-store` in `wit/provider.wit`
- `TaskList`, `Task` (title, notes, due day, done, important), served
  through `tasks-store` in `wit/provider.wit`
- Every object carries its provider ID and a sync state, so changes map back
  to the right backend.

Where the backends differ (labels versus folders, native versus derived
threads), the provider normalises and the model keeps the original
information.

## Security

Every incoming message and every third-party add-on is treated as hostile.
The core is the only trusted component; it holds all secrets and mediates
every privileged action.

### Threat model

| Attacker | Goal | Main defences |
| --- | --- | --- |
| Malicious email | Run code, spoof the UI, track the reader, phish credentials, deliver malware | Sandboxed rendering, remote content blocked, link and sender checks, attachment rules |
| Malicious or compromised add-on | Read mail, steal tokens, exfiltrate data | WASM and iframe sandbox, manifest permissions, network allowlist, no token access, consent on permission changes |
| Network attacker | Read or modify traffic | TLS only with full certificate validation, no plaintext fallback |
| Stolen or shared device | Read the local mail cache or reuse tokens | OS keychain, SQLCipher-encrypted cache, token revocation on account removal |
| Supply chain | Ship malicious code through a dependency or a fake update | Few dependencies, audits in CI, lockfiles, signed releases and updates, SBOM |

### Rendering messages

- HTML mail renders in a sandboxed iframe: no JavaScript, no forms, no
  same-origin, strict CSP.
- Remote content (images, fonts, CSS) is blocked by default and allowed per
  sender. An optional image proxy hides the reader's IP address.
- Links show their real target before opening; punycode and lookalike domains
  trigger a warning; known tracking parameters are stripped.
- Read receipts (`Disposition-Notification-To`) are never sent automatically.

**How it works today.** A view asks for a message with `mail.message`. The
core fetches the body through the provider and sanitizes the HTML with
ammonia: scripts, event handlers, forms, frames, `<base>`, `<meta>` and
`<link>` go, and so does every URL attribute except a link's `href` and an
image's `src`. Each link is rewritten to `stillpost-message://localhost/link?to=…`.
A click on it reaches the app, which answers 204, so the frame stays put. The
shell then shows the real target, with a warning for internationalised
(`xn--`) domains, and opens only `http`, `https` and `mailto` links. Remote
images are removed unless the sender is trusted, and the view is told so it
can offer to trust the sender (`mail.allowRemoteContent`, which needs
`mail:write`). The rendered page is kept under a random token, and the app
serves it as `stillpost-message://localhost/<token>` with a CSP that allows
inline styles and `data:` images only, plus HTTPS images for a trusted
sender. What markup filtering misses, such as `url()` in CSS, the CSP
refuses. The view loads the page in a nested iframe with `sandbox=""`.

### Phishing and sender authenticity

- SPF, DKIM and DMARC results from the `Authentication-Results` header are
  shown quietly next to the sender.
- Display-name spoofing is flagged: a known contact's name with a different
  address.
- First-time senders are marked.

### Attachments

- Never opened automatically. Executable types and double extensions
  (`invoice.pdf.exe`) trigger a warning.
- The detected file type is checked against the extension.
- Previews (PDF, images) render in the same sandbox as messages.

### Credentials and local data

- OAuth 2.0 with PKCE; tokens live only in the OS keychain (macOS Keychain,
  Windows Credential Manager, Secret Service on Linux).
- Add-ons never receive a token. The core performs authenticated requests for
  providers.
- Removing an account revokes its tokens and deletes its local cache.
- The local cache is always encrypted with SQLCipher, under a random key
  created on first start and kept in the keychain. There is no setting: it
  costs little and protects every user. A cache from before encryption is
  encrypted in place. If the key is lost, the cache starts empty: accounts
  are added again and their mail syncs anew.
- Logs contain no message content or addresses unless debug logging is
  switched on explicitly.

### The app itself

- Tauri capabilities restrict the front end to an explicit allowlist of core
  commands.
- The main window never loads remote content and runs under a strict CSP.
- Releases are code-signed (Apple Developer ID, Windows Authenticode) and
  updates are signature-checked by the Tauri updater.
- CI runs `cargo-deny` (advisories, licences, sources) and, once there is a
  front end, `npm audit`; every release publishes an SBOM. Reproducible builds
  are a later goal.

### End-to-end encryption (later)

- OpenPGP (`rpgp` or Sequoia) and S/MIME as a privileged add-on type with its
  own contract in the rendering pipeline.
- Decrypted parts are never rendered in one HTML document together with
  unencrypted or remote content (the lesson from EFAIL).
- The rendering pipeline exposes this hook from v1, even before an encryption
  add-on exists.

## Under the hood

The client is offline-first: the UI reads only from the local cache, and the
sync engine keeps that cache in step with each provider.

| Area | Approach |
| --- | --- |
| Sync engine | Delta sync per provider (JMAP `/changes`, Graph delta queries); push where available; outbox queue with retries and idempotent submission; server wins on conflicts, local drafts are never lost |
| Mail parsing | The `mail-parser` crate (from the Stalwart project); size and nesting limits against resource exhaustion; continuous fuzzing |
| Threads | Native JMAP threads; for Graph, `conversationId` plus `References`/`In-Reply-To` headers |
| Search | Local full-text index (SQLite FTS5 or Tantivy) for cached mail, server-side search for older mail |
| Calendar | iCalendar semantics: time zones, recurrence rules with exceptions, invitations (iMIP accept/decline). Planned as its own workstream |
| Performance | Virtualised lists for 100,000+ messages; bodies loaded on demand; cold start under 1 s as a target |
| Background | Tray mode, native notifications, sync while the window is closed, battery-aware intervals |
| Account setup | Autodiscovery (JMAP `.well-known`, Outlook sign-in) instead of server forms |
| Sending | Undo send (short delay before submission), forgotten-attachment warning |
| Data ownership | Export as `.eml`/mbox, settings import/export; no telemetry, or opt-in only |
| Accessibility & i18n | Screen-reader support and translations (English, German) from the first release |
| Migrations | Versioned database schema per add-on and versioned contracts with a defined upgrade path |
| Testing | Integration tests against Stalwart in Docker, Graph tests against a test account or recorded fixtures, parser fuzzing, contract snapshot tests |

### Sync

Each account has one background watcher in the core. The provider component
works out what changed and returns it in the neutral model of the
`stillpost:provider/mail-store` contract; the core stores it and runs the push
connection. For JMAP it works like this:

1. **First sync:** all mailboxes and the newest 500 email summaries, in one
   request. Older mail is loaded on demand.
2. **Later syncs:** `Mailbox/changes` and `Email/changes` from the stored
   state, with the created and updated objects fetched in the same request
   through result references. The engine repeats while the server reports
   more changes. When the server can no longer compute changes from the
   stored state (`cannotCalculateChanges`), that type starts over with a
   first sync.
3. **Push:** after each sync the watcher asks the provider for a push URL
   (JMAP: the session's EventSource), listens on it, and syncs again whenever
   the provider says an event is a change (JMAP: a `StateChange` for the
   account's mail). Events that arrive during a sync are coalesced into one
   follow-up sync.
4. **Fallback:** a server without EventSource is polled every five minutes.
   A failed connection is retried after 15 seconds, doubling up to five
   minutes, and every retry starts with a sync, so no change waits for push.

The window reads only the cache and hears from the watcher when an account
has synced or failed to.

**Outbox.** Every local change waits in the cache's outbox until the server
has it. That covers flags, moves, removed drafts and messages to send.
Drafts are kept in the cache first and saved to the server when it is
reachable. A change shows in the cache at once. The core replays the outbox
in order: when a view makes a change, and before every sync, so the server's
answer already includes it. Errors come in two kinds:

- The server cannot be reached, or fails (`unreachable`, HTTP 5xx, an
  expired token). Replay stops, the entry stays, and the next sync retries.
- The server refuses. A flag or move is dropped and the cached email
  restored, so the server wins. A refused message is never dropped: it waits
  as failed until the user retries it or turns it back into a draft.

Sending is idempotent: the core gives each message a `Message-ID` when it
enters the outbox. Before sending, the provider looks for that ID on the
server. If an earlier attempt got further than its answer did, the message
is either already sent or only needs submitting. A draft changed on another
device keeps both versions: JMAP emails are immutable, so saving creates a
new one, and a replaced draft that is already gone is not an error.

### Hard to retrofit

These go into the first version, because adding them later means redesigning
the core:

1. Sandboxed message rendering and a strict CSP for the app.
2. Token handling only in the core, through the OS keychain.
3. Add-on permission model and sandbox, including consent on permission
   changes.
4. Offline-first sync with an encrypted local cache.
5. Signed releases and updates.
6. Extension points in the rendering pipeline for encryption add-ons.

## Roadmap

The work runs in five phases; each ends at a gate that proves one
architectural claim before the next phase builds on it. Phases are ordered,
not dated.

| Phase | Scope | Gate |
| --- | --- | --- |
| 0 · Foundation | Architecture, contract drafts (`mail.store`, manifest, permissions), repository, CI with audits | Contracts and manifest reviewed |
| 1 · Core and mail on Stalwart | Tauri shell, add-on host and sandbox, keychain, sync engine, JMAP provider, Mail Classic | Usable every day on Stalwart; Mail Classic uses only the public API |
| 2 · Outlook | Microsoft Graph provider, Entra app registration, several accounts side by side | The same mail view serves both providers with no provider-specific UI code |
| 3 · Calendar and tasks | Calendar module (day and week), tasks module, event-bus actions such as "Create task" | A sample third-party add-on built only with the public SDK |
| 4 · Ecosystem and 1.0 | SDK docs, registry, add-on signing, signed releases on all three platforms | Contracts frozen at 1.0 |

Phase 2 is the real test of the provider-neutral data model; phase 3 is the
real test of the add-on API.

## Open questions

- Stalwart calendar access: JMAP for Calendars or CalDAV, depending on the
  server version.
