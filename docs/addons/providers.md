# Writing a provider

A provider connects Stillpost to a kind of server. It signs accounts in and serves their
mail, calendars or tasks. The core caches what it serves, and views read from that
cache through the SDK. Views never talk to a provider directly.

A provider is a [WebAssembly component](https://component-model.bytecodealliance.org/)
that the core runs in wasmtime
([ADR 3](../decisions/0003-wasmtime-component-model-for-add-on-logic.md),
[ADR 4](../decisions/0004-accounts-are-sign-ins-served-by-provider-add-ons.md)). It
implements the interfaces in [`wit/provider.wit`](../../wit/provider.wit) and reaches the
outside world only through what the core imports into it.

The example to read alongside this page is
[`examples/notebook`](../../examples/notebook): a tasks provider that keeps its tasks in
its own database, so it runs without a server.

## Pick a world

A world in `provider.wit` names what a component imports and exports. Pick the one that
matches the contracts the provider serves:

| World | Exports | Manifest `provides` |
|---|---|---|
| `account-provider` | `account` | none: the base the others include |
| `mail-provider` | `account`, `mail-store` | `mail.store` |
| `calendar-provider` | `account`, `calendar-store` | `calendar.store` |
| `tasks-provider` | `account`, `tasks-store` | `tasks.store` |
| `mail-and-calendar-provider` | `account`, `mail-store`, `calendar-store` | both |
| `groupware-provider` | all four | all three |

Every world imports `http` and `database`, and exports `account`. The stores share
the `account` record and the `error` variant from `types`.

## Set up the crate

Rust with [`wit-bindgen`](https://github.com/bytecodealliance/wit-bindgen) is the tested
way. Copy `wit/provider.wit` into your crate, then:

```toml
# Cargo.toml
[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.64.0"
```

```rust
// src/lib.rs
wit_bindgen::generate!({ world: "tasks-provider", path: "wit" });

use exports::stillpost::provider::account::{self, SignedIn};
use exports::stillpost::provider::tasks_store::{self, Account, Changes, Details, Error};
use stillpost::provider::{database, http};

struct MyProvider;

impl account::Guest for MyProvider { /* sign_in */ }
impl tasks_store::Guest for MyProvider { /* sync, create, update, remove */ }

export!(MyProvider);
```

Build it for WASI 0.2, which produces a component directly:

```sh
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
```

The file lands at `target/wasm32-wasip2/release/<crate>.wasm`, with the crate name's `-`
written as `_`.

Other languages work if they produce a WASI 0.2 component for one of these worlds, but
none of them is tested yet.

## The manifest

```toml
key      = "RWQ…"               # your public key, as for a view
id       = "org.example.notebook"
version  = "0.1.0"
provides = ["tasks.store"]
network  = []                   # other hosts it may reach, without credentials

[contributes.account]
discovery = ["domains"]
domains   = ["notebook.example"]
server    = "https://notebook.example"
sign-in   = ["password"]
```

A provider needs no `permissions`, `languages` or `[contributes.rail]`: it has no SDK
calls and no strings of its own, and Settings lists it by its `id`.

`[contributes.account]` tells the core how to find a server for an address and how to
sign in:

| Field | What it does |
|---|---|
| `discovery` | `jmap`: look for a JMAP session at the address's domain, then at `mail.` and `jmap.` hosts. `domains`: the address's domain is one of `domains`, served at `server`. A user can always type a server's address instead. |
| `domains`, `server` | For `domains` discovery. |
| `sign-in` | `password` (a username and an app password) and `browser` (OAuth in the system browser), in the order offered. |
| `[contributes.account.oauth]` | For `browser` sign-in against a fixed identity provider: `authorization-endpoint`, `token-endpoint`, `client-id` and `scopes`. Without it, the core uses the server's own OAuth metadata, or asks the user. |

The core runs the sign-in flow itself and keeps the credentials in the system keychain.
The provider never sees a password or a token, nor the username. The core does not
contact the server before `sign-in`: checking the credentials there is the provider's
job, and a provider whose server has nothing to check, like Notebook, may skip it.

## What the core gives a provider

### `http`

`http.send(request)` makes one HTTPS request, or plain HTTP on loopback.

- To the **account's origin**, the core attaches the account's credentials and renews
  expired OAuth tokens on its own.
- To the hosts in `network`, it sends the request without credentials.
- Anything else fails with `not-permitted`.
- Any method: `get`, `post`, `put`, `patch`, `delete`, or `other("PROPFIND")`.
- `headers` go out as given, except `authorization`, `cookie` and the connection's own
  headers (`host`, `content-length` and the like): the core sets those, and refuses a
  request that names one.
- Bodies are text: JSON unless `headers` name another `content-type`, such as
  `application/xml` for CalDAV.
- Redirects are returned, not followed: the provider decides whether to follow one, from
  the `location` among the response's `headers`. Header names arrive in lowercase.
- Responses are capped at 64 MiB.

### `database`

`database.execute(sql, params)` and `database.query(sql, params)` work on the add-on's
own SQLite database. The core keeps it encrypted, next to its cache.

- It holds only the add-on's own tables: there is no other database to attach, and no
  pragmas.
- Limits: at most 100 MiB, five seconds per statement, 10,000 rows per query.
- Removing the add-on deletes the database.

### WASI basics

Clocks, random numbers and standard output, which Rust's `std` needs on
`wasm32-wasip2`. There are no files, sockets or environment variables.

### Limits

Every call runs under limits. A call that goes past one is stopped and fails:

- Fuel of about five billion WebAssembly instructions. Waiting on the network is free.
- 256 MiB of memory.
- Five minutes of wall-clock time, network included.

Don't keep state in memory between calls: the core may start a fresh instance for each
operation. Keep it in the sync state the core hands back, or in the database.

## The contracts

### `account.sign-in`

`sign-in(server)` runs once, when the user adds an account. `server` is the address the
user signed in at. The core attaches the fresh credentials to requests to its origin.
Check them, then return:

- `remote-id`: the server's own ID for the account
- `name`: a name for people, such as the address
- `server`: the URL to serve the account from, on the same origin
- `contracts`: what the account offers, such as `["mail.store", "calendar.store"]`

The core names the account after the provider, the server and `remote-id`, such as
`org.example.notebook:https://notebook.example:jane`. Signing in again with the same
three updates that account instead of adding one, so derive `remote-id` from the server
or the sign-in, never at random.

An empty `contracts` list fails the sign-in with "offers nothing Stillpost can use".
Return `unauthorized` when the server rejects the credentials, and `redirected(url)` when
the server sends the sign-in elsewhere, such as to a login page in front of it. The
other errors are those of [Errors](#errors).

### Syncing

Each store has a `sync` that returns one round of `changes` since a `state`. The state
is a string of your own; the core stores it between syncs and passes it back:

- A state of `none` asks for everything.
- `…-reset: true` makes the core drop what it cached before applying the round.
- `more: true` makes the core call `sync` again at once, with the new state. Use it to
  page through a large first sync.
- The list of mailboxes, calendars or task lists in a round is the complete set when
  the contract says so; the core drops the others.

`calendar-store.sync` also receives a `window`, a `span` of time to serve, and sends
occurrences: the server expands recurring events
([ADR 5](../decisions/0005-calendar-events-sync-as-occurrences-in-a-window.md)).
The window is a pair of UTC timestamps in milliseconds, from 60 days before the current
month's start to 305 days after it; it moves when the month changes. Keep the window in your
`state` and answer a changed window with a reset. All-day events are placed by their UTC
days. A `color` of `none` lets the view pick one.

The core syncs each account every five minutes, again after each write, and mail at once
when its `push-url` announces a change. After a failure it retries with a backoff from 15 seconds to five
minutes. `mail-store` adds `push-url` and `is-change` for servers that announce changes over
server-sent events.

The Notebook example returns everything every time, with `tasks-reset`. A provider for
a real server keeps a state such as a JMAP `state` string or a delta link, and returns
only what changed.

### Writing

`create`, `update` and `remove` change the server; `create` returns the new item's ID.
A missing item in `remove` is not an error. IDs must be unique within the account and
stable across syncs, or the views lose track of what the user selected. A store the
server serves read-only, such as a holiday calendar, returns `failed` from every write. `mail-store.submit` must be idempotent by
`message-id`: a retry after a lost answer must not send twice.

### Errors

Each store interface has the same four errors; `account` adds `redirected`. Pick the one that says what happened:

| Error | When |
|---|---|
| `unauthorized` | The server rejected the account's credentials. |
| `not-permitted` | The provider tried to reach a URL it may not. `http.send` returns it; pass it on. |
| `unreachable` | The server could not be reached or failed. The same call may succeed later. |
| `failed` | The server refused the call. Repeating it will not help. |

## Packaging

A provider's package holds `addon.toml` and `component.wasm`, signed like any other
package:

```sh
mkdir package
cp addon.toml package/
cp target/wasm32-wasip2/release/my_provider.wasm package/component.wasm
stillpost-package pack package --key ~/.config/stillpost/author.key
```

Installing it shows that the add-on sets up accounts. Its accounts then appear under
Accounts like any other, and their contracts can be switched off per account.
`scripts/build-example.sh` packs `examples/notebook` this way. The end-to-end test
`e2e/examples.test.mjs` installs it, adds an account, and creates a task through it.

## Testing

Put the logic that turns server answers into `changes` into plain functions and test
them with `cargo test` on the host. The generated bindings only link inside the
component, so everything that calls `http` or `database` is tested in the app: install
the package, add an account, and watch it sync. `e2e/examples.test.mjs` shows how to
automate that.

See [Writing add-ons](README.md#packaging-and-signing) for keys and signing.
