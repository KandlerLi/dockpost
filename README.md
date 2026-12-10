# Stillpost

Calm mail. Nothing more.

Stillpost is an open-source mail client for Windows, macOS and Linux with a
deliberately small core. Everything a user sees, including the mail view
itself, is an add-on that can be disabled, removed or replaced.

> **Status:** phase 1 in progress. The app starts, but cannot show mail yet.

## Goals

- Native on Windows, macOS and Linux (Tauri shell, Rust core).
- JMAP servers (first target: Stalwart) and personal Outlook.com accounts.
- Every feature beyond the core is an add-on: mail view, calendar, tasks,
  contacts, themes, providers.
- Secure by default: hostile mail and untrusted add-ons are the expected case.

The design, add-on model, security model and roadmap are in
[docs/architecture.md](docs/architecture.md).

## Repository layout

| Path | What it is |
| --- | --- |
| `ui/` | The shell UI (Svelte, TypeScript, Vite): rail, command palette, design tokens |
| `crates/stillpost-app` | The desktop app (Tauri 2): window, CSP, capabilities, core commands |
| `crates/stillpost-addon` | The add-on manifest (`addon.toml`): id, version, provided and required contracts, permissions, network allowlist, UI contributions; reading and verifying add-on packages |
| `crates/stillpost-package` | `stillpost-package`, the command authors pack and sign their add-ons with, and that checks the registry's index |
| `registry/` | The add-on registry's index, changed by pull request and checked by CI |
| `crates/stillpost-model` | The provider-neutral mail model: accounts, mailboxes, threads, emails, attachments |
| `crates/stillpost-cache` | The local SQLite cache of the mail model, with versioned migrations |
| `crates/stillpost-jmap` | Sans-IO JMAP client for mail: session discovery, requests with result references, mailboxes, email summaries and `/changes` for incremental sync, and the mapping to the model |
| `crates/stillpost-core` | The core: accounts, credentials in the OS keychain, OAuth, sync, and the add-on host that runs provider components in wasmtime |
| `crates/stillpost-jmap-provider` | The built-in JMAP provider, a WebAssembly component (`wasm32-wasip2`) that the core builds and embeds |
| `crates/stillpost-test-provider` | A deliberately misbehaving provider component for the add-on host's limit tests |
| `wit/` | The contracts between the core and add-on components, as WIT interfaces (`stillpost:mail`) |
| `packages/sdk` | `@stillpost/sdk`, what add-on views use to reach the core: typed calls, events and design tokens over a MessagePort |
| `addons/` | The built-in add-ons, each with its `addon.toml`; `npm run build` builds them into `dist-addons/`, which the app embeds |
| `packages/components` | `@stillpost/components`, Svelte components for add-on views, styled by the design tokens |
| `addons/mail-classic` | The default mail view, filling the `mail.view` slot through the SDK only: folders (reorder, hide and pick icons under "Edit"), message list, reading pane, writing and replying (C, R) with drafts and an outbox, archive with undo, turning an email into an event or task through other views' actions, keyboard shortcuts (J/K, E, Z, U, S, F) |
| `addons/calendar` | The default calendar view, filling the `calendar.view` slot through the SDK only: day and week view with an all-day row, overlapping events side by side and the current time; calendars of every account shown or hidden; creating, editing and removing events, one occurrence or the whole series; keyboard shortcuts (T, J/K, N, D, W) |
| `examples/today` | A sample outside add-on, built from the packed SDK packages only: today's events and the tasks due |
| `addons/tasks` | The default tasks view, filling the `tasks.view` slot through the SDK only: tasks due today across lists, every list of every account, adding, completing, starring and editing tasks (title, notes, due day), keyboard shortcuts (N, T, J/K, X, E) |

The remaining core services and the first add-ons follow in phase 1.

## Add-on manifest

```toml
id          = "org.example.inbox-zero"
version     = "0.3.0"
provides    = ["mail.view"]
requires    = ["mail.store ^1"]
permissions = ["mail:read", "mail:write", "notifications"]
network     = []            # hosts the add-on may reach through the core

[contributes]
rail     = { icon = "inbox.svg", title = "Inbox Zero" }
commands = ["snooze", "archive-all"]
settings = "settings.json"

[[contributes.actions]]     # what other views can hand this one
id      = "snooze-email"
title   = "Snooze"
titles  = { de = "Zurückstellen" }
accepts = "email"
```

Unknown fields and unknown permissions are rejected. Network hosts are plain
hostnames: no scheme, port or wildcard. An add-on with a view needs
`[contributes.rail]`: its title and an icon, an `.svg` or `.png` file inside the
add-on, which the rail shows as a silhouette in the theme's colours (draw it on a
24×24 grid, its shape opaque and the rest transparent).

## Add-on packages

An add-on built outside this repository is installed from a package: a zip
archive with `addon.toml` at its root, next to a view's built files
(`index.html` and what it loads) and, for a provider, its component as
`component.wasm`, signed by its author
([ADR 7](docs/decisions/0007-authors-sign-add-ons-and-the-registry-pins-their-keys.md)).
`stillpost-package` makes one:

```sh
cargo install --git https://github.com/KandlerLi/stillpost stillpost-package
stillpost-package keygen ~/.config/stillpost/author.key   # once; asks for a password
# put the printed key = "…" line into addon.toml, above its first [table]
stillpost-package pack dist --key ~/.config/stillpost/author.key
```

`pack` writes `<id>-<version>.zip` with `signature.minisig`, a signature over every
other file, and checks the result as Stillpost will. Keep the secret key: updates
must be signed with the same one. Without `--key` and without a `key` in the
manifest, the package is unsigned.

Settings installs a package from a file, or from the add-on registry under
*Available add-ons*. [`registry/`](registry) holds the registry's index and how
to list an add-on there.

[`examples/today`](examples/today) is such an add-on, depending only on
`@stillpost/sdk` and `@stillpost/components`; `scripts/build-example.sh` builds
it in a folder outside this workspace from the packages as npm packs them and
signs it with a key made for that build, into `dist-examples/org.example.today.zip`.

Install it under Settings → Add-ons → "Install from file…". Stillpost shows what
the add-on asks for and installs it only once you agree; an update asks again
only when it asks for more or is signed by another key. An unsigned package
installs only after a warning. IDs starting with `stillpost.` are kept for the
built-in add-ons. Removing an add-on deletes its settings and its database; a
provider can be removed once no account uses it.

## Development

Requires [rustup](https://rustup.rs) (the toolchain version and the
`wasm32-wasip2` target are pinned in `rust-toolchain.toml`), Node.js 22.12 or later, and Tauri's
[system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
npm ci
npm run tauri dev       # the app with live reload for the shell
```

The app embeds the add-ons when it is compiled, so after changing one, restart
`npm run tauri dev`.

On Linux, `scripts/linux-dev-icon.sh` gives the development build its icon in
the dock; installed packages bring their own desktop entry.

Checks, as CI runs them:

```sh
npm run check && npm test && npm run build
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`npm run build` comes first: the app crate embeds the built UI from `dist/`.
CI also runs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny)
(`deny.toml`) for advisories, licences and sources, plus Trivy and Gitleaks.

The integration test signs in to a real [Stalwart](https://stalw.art) server, then saves,
sends, renders, flags and moves mail. `scripts/stalwart-test-server.sh` starts a throwaway
server in Docker on `localhost:8080` with the account the test uses:

```sh
scripts/stalwart-test-server.sh
cargo test -p stillpost-core --test stalwart -- --ignored
docker rm -f stillpost-stalwart   # when done
```

The end-to-end tests in `e2e/` drive a build of the app through its UI with
WebDriver, headless and in a throwaway session (own X server, D-Bus, keyring and
data folders). On Linux they need `tauri-driver` (`cargo install tauri-driver --locked`),
WebKitWebDriver (`webkit2gtk-driver`), `xvfb-run` and `gnome-keyring`:

```sh
npm run e2e
```

The mail scenarios run only when `STILLPOST_E2E_STALWART=1` is set and the
Stalwart test server above is up. To save Actions minutes, CI runs the Stalwart
and end-to-end jobs only when started by hand (*Run workflow*).

## Licence

[MPL-2.0](LICENSE). Add-ons talk to Stillpost only through its contracts, so
they may use any licence.
