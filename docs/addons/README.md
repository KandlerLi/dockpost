# Writing add-ons

Everything Stillpost shows or connects to is an add-on. There are two kinds:

- A **view** is a web page that the shell shows in a sandboxed iframe, with an icon in
  the rail. It reaches mail, calendars, tasks and its own settings only through
  [`@stillpost/sdk`](sdk.md). The built-in Mail, Calendar and Tasks are views.
- A **provider** is a WebAssembly component that the core runs. It signs accounts in
  and serves their mail, calendars or tasks from a server. JMAP and Outlook.com are
  providers. See [Writing a provider](providers.md).

This page walks through a view, from an empty folder to an installed package. Two
working examples go with it:

- [`examples/today`](../../examples/today), a view
- [`examples/notebook`](../../examples/notebook), a provider

## Start from the example

Copy `examples/today` into a folder of your own. It uses Svelte and Vite, but nothing
requires them: any build that ends in plain HTML, JavaScript and CSS works.

```sh
cp -R examples/today ~/src/my-addon && cd ~/src/my-addon
npm install
npm run build        # writes dist/, with addon.toml copied in
```

`@stillpost/sdk` and `@stillpost/components` ship TypeScript and Svelte source, so a
view needs a bundler such as Vite or esbuild. They are not on npm yet: outside this
repository, run `npm pack` in `packages/sdk` and `packages/components` and install the
tarballs (`npm install ../stillpost-sdk-0.1.0.tgz`).

The page connects to the shell first, then renders:

```ts
import { connect } from "@stillpost/sdk";

const stillpost = await connect();        // resolves once the shell has answered
const accounts = await stillpost.mail.accounts();
```

`connect()` only resolves inside Stillpost. Opening `index.html` in a browser shows
nothing, so test in the app.

## The manifest

Every add-on has an `addon.toml` at the root of its package:

```toml
key         = "RWQ…"            # your public key, from stillpost-package keygen
id          = "org.example.inbox-zero"
version     = "0.3.0"
provides    = ["inbox-zero.view"]
permissions = ["mail:read", "mail:write"]
network     = []                # providers only: hosts it may reach
languages   = ["en", "de"]

[contributes.rail]
icon  = "inbox.svg"
title = "Inbox Zero"

[[contributes.actions]]         # what other views can hand this one
id      = "snooze-email"
title   = "Snooze"
titles  = { de = "Zurückstellen" }
accepts = "email"
```

Unknown fields are refused, so are unknown permissions. The fields:

| Field | What it does |
|---|---|
| `id` | Reverse DNS, such as `org.example.notes`: at least two dot-separated labels of lowercase letters, digits and `-`. IDs starting with `stillpost.` belong to the built-in add-ons. |
| `version` | Semantic versioning. The registry offers the highest listed version as an update. |
| `key` | The author's Ed25519 public key in minisign format. A package whose signature does not verify against it is refused. See [Packaging and signing](#packaging-and-signing). |
| `provides` | The contracts it fills. A name ending in `.view` makes it a view with a rail entry; the part before `.view` is yours to choose; `mail.view` is the view Stillpost opens at start. A provider names the stores it serves: `mail.store`, `calendar.store`, `tasks.store`. |
| `requires` | The contracts it needs, with a semver range, such as `"calendar.store ^0.1"`. Read but not enforced yet; state it anyway. |
| `permissions` | What its SDK calls may do. See [Permissions](#permissions). |
| `network` | Providers only: plain hostnames it may reach without the account's credentials, such as `api.example.com`. No scheme, port or wildcard. |
| `languages` | The languages its strings come in. A view needs `en`. |
| `[contributes.rail]` | Required for a view: `title`, and `icon`, an `.svg` or `.png` inside the package. The rail draws it as a silhouette in the theme's colours: draw it on a 24×24 grid, with the shape opaque and the rest transparent. Only its alpha counts, so its colours, `currentColor` included, do not matter. |
| `[[contributes.actions]]` | Actions other views can invoke with data. See [Actions](#actions-between-views). |
| `[contributes.account]` | Providers only: how accounts are found and signed in. See [Writing a provider](providers.md#the-manifest). |
| `contributes.commands`, `contributes.settings` | Reserved. Views register palette commands at run time instead, with `shell.commands`. |

## Permissions

The core checks every call against the manifest. A call without its permission
rejects with the error code `not-permitted`. The user sees the permissions before
installing, and again when an update asks for more.

| Permission | Allows |
|---|---|
| `mail:read` | `mail.accounts`, `mailboxes`, `emails`, `message`, `drafts`, `outbox` |
| `mail:write` | `mail.update`, `allowRemoteContent`, `saveDraft`, `discardDraft`, `editSend` |
| `mail:send` | `mail.send`, `retrySend` |
| `calendar:read` | `calendar.calendars`, `events` |
| `calendar:write` | `calendar.create`, `update`, `remove` |
| `tasks:read` | `tasks.lists`, `tasks` |
| `tasks:write` | `tasks.create`, `update`, `remove` |
| `contacts:read`, `contacts:write`, `notifications` | Reserved for contracts that are not built yet. |

Storage, commands and actions need no permission. Ask only for what the add-on uses.

## The sandbox

A view runs in an iframe with `sandbox="allow-scripts"` and an opaque origin, under
this Content Security Policy:

```text
default-src 'none'; script-src <own files>; style-src <own files>; img-src <own files> data:;
font-src <own files>; connect-src 'none'; frame-src <rendered messages>; base-uri 'none';
form-action 'none'; frame-ancestors <the shell>
```

In practice:

- **No network.** `fetch`, WebSockets and remote images are blocked. Data comes through
  the SDK. A view that needs a web service gets a provider to talk to it.
- **Only its own files.** Everything it loads must be in the package and referenced
  by relative paths. With Vite, set `base: "./"`. Inline `<script>` and `<style>`
  elements are blocked, but `style` attributes and `element.style` work.
- **No browser storage.** `localStorage`, `IndexedDB` and cookies are not available to
  an opaque origin. Use [`storage`](sdk.md#storage) instead.
- **No popups, forms or top navigation.** Links in rendered messages open in the
  system browser through the shell.
- **Rendered mail** loads into a nested iframe with `sandbox=""`, from the URL that
  `mail.message` returns.

## The view's lifecycle

### Connecting

`connect()` posts a ready message to the shell and resolves with the client once the
shell hands over a `MessagePort`. Call it once, at start. Every call returns a promise.
A refused call rejects with a `StillpostError`, which has a stable `code`, `values` for
the message, and an English `message`.

### Language

`stillpost.language` is the language to show. It is already resolved against your
manifest's `languages`: the user's language, its base language, or English. A
`language` event says when it changes. The SDK has a small translation helper:

```ts
import { errorText, translate, type Catalogs } from "@stillpost/sdk";
import en from "./locales/en.json";
import de from "./locales/de.json";

const catalogs: Catalogs = { en, de };
let t = translate(catalogs, stillpost.language);
stillpost.on("language", ({ language }) => (t = translate(catalogs, language)));

t("list.count", { count: 3 });            // picks "list.count.one" or "list.count.other"
errorText(t, error);                      // "error.<code>" from your catalog, else the English message
```

The shell sets `lang` on the view's `<html>` element.

### Theme

The shell sends its design tokens as CSS custom properties on the view's root element,
and sends them again when the theme changes. It sets `color-scheme` too. Style with them,
and the view follows light and dark mode:

| Token | Use |
|---|---|
| `--paper`, `--surface` | Backgrounds: the page, and raised parts |
| `--ink`, `--muted` | Text, and secondary text |
| `--line`, `--hover` | Borders, and hovered rows |
| `--accent`, `--accent-ink` | The accent colour, and text on it |
| `--shadow`, `--radius` | Raised elements |
| `--ease`, `--fast` | Transitions |

There is no token for errors or fonts: pick your own, and give every token a fallback
(`var(--ink, #222)`) so the first frame before the tokens arrive is readable.

[`@stillpost/components`](../../packages/components) has a `Button` and a `Toast`
styled with these tokens, for Svelte views.

### Keeping current

The core syncs in the background. `mail.synced`, `calendar.synced` and `tasks.synced`
say when an account has new data: load again then. Each event's `error` is set when that
sync failed.

There is no event for an account being added or removed: `mail.synced` for an account
you have not seen means a new one, and `mail.accounts()` is the current list.
`mail.mailboxes` returns each mailbox's `unread` and `total` email counts.

### Commands and keys

The shell's command palette (Ctrl K) lists the commands a view registers with
`stillpost.shell.commands([...])`. A run arrives as a `command` event. Keys pressed
inside the view stay in the view, so it handles its own shortcuts. `shortcut` in a
command is only shown. Ctrl K itself is passed on to the shell. A view stays loaded once
opened, and its registration lasts as long as the view does; register again on a
`language` event so the titles follow the language. Running a command shows the view
before the event arrives.

### Storage

`stillpost.storage.get(key)` and `set(key, value)` keep JSON values for this add-on.
The core keeps them encrypted, and no other add-on sees them. The limits are 1000 keys
and 1 MiB in all. Removing the add-on removes them.

### Actions between views

A view can offer to do something with another view's data without either importing the
other. For example, Mail offers "Create event", which Calendar contributes:

```toml
[[contributes.actions]]
id      = "create-event"
title   = "Create event"
titles  = { de = "Termin anlegen" }
accepts = "email"
```

The view that has the data lists what others offer, and invokes one:

```ts
const offered = await stillpost.actions.list("email");      // [{ addon, id, title }]
await stillpost.actions.invoke(offered[0], { account, email, subject, from, receivedAt, preview });
```

The shell shows the target view and hands it the data as an `action` event. The target
lets the user finish, so nothing is saved unseen:

```ts
stillpost.on("action", ({ id, data }) => {
  if (id === "create-event") openForm(data as EmailData);
});
```

`email` is the only kind of data so far. Its fields are in `EmailData`; `emailNote()`
turns one into a short note.

## Packaging and signing

A package is a zip archive with `addon.toml` at its root. Next to it go the view's built
files (`index.html` and what it loads) and, for a provider, `component.wasm`. The archive
also holds `signature.minisig`, the author's signature over every other file
([ADR 7](../decisions/0007-authors-sign-add-ons-and-the-registry-pins-their-keys.md)).
`stillpost-package` makes one:

```sh
cargo install --git https://github.com/KandlerLi/stillpost stillpost-package
stillpost-package keygen ~/.config/stillpost/author.key   # once; asks for a password
# put the printed key = "…" line into addon.toml, above its first [table]
stillpost-package pack dist --key ~/.config/stillpost/author.key
```

`keygen` writes the secret key and prints the public `key = "…"` line; `--unencrypted`
skips the password, for build machines. `pack` writes `<id>-<version>.zip`, or the
path given with `--out`, after checking the manifest, that `[contributes.rail]` names an
icon in the package, and that a provider has a `component.wasm` built as a component
with a `*.store` contract and `[contributes.account]`. `stillpost-package --help` lists
the commands. Keep the
secret key: every update must be signed with it. Stillpost treats an update signed by
another key like a new add-on, and warns about it. Packages without a signature still
install from a file, after a warning.

## Installing and publishing

In Stillpost, open Settings and choose *Install from file…*. The dialog shows what the
add-on asks for. Installing a newer version replaces the old one; removing an add-on
deletes its settings and data.

To make an add-on available to everyone, list it in the registry. See
[`registry/README.md`](../../registry/README.md).
