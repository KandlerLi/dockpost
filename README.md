# Dockpost

Calm mail. Nothing more.

Dockpost is an open-source mail client for Windows, macOS and Linux with a
deliberately small core. Everything a user sees, including the mail view
itself, is an add-on that can be disabled, removed or replaced.

> **Status:** before 1.0. Mail, calendars and tasks work with JMAP servers such as
> Stalwart and with Outlook.com; add-ons install from files.

Website: [dockpost.org](https://dockpost.org)

![The mail view: folders and an inbox](docs/screenshots/mail.png)

<img src="docs/screenshots/calendar.png" alt="A week in the calendar view" width="38%"> <img src="docs/screenshots/tasks.png" alt="A task list" width="58%">

## Goals

- Native on Windows, macOS and Linux (Tauri shell, Rust core).
- JMAP servers (first target: Stalwart) and personal Outlook.com accounts.
- Every feature beyond the core is an add-on: mail view, calendar, tasks,
  contacts, themes, providers.
- Secure by default: hostile mail and untrusted add-ons are the expected case.

The design, add-on model, security model and roadmap are in
[docs/architecture.md](docs/architecture.md).

## Installing

Download the installer for your system from the
[releases page](https://github.com/dockpost/dockpost/releases). The builds are not
signed yet ([#35](https://github.com/dockpost/dockpost/issues/35)), so each system warns before the first start:

| System | File | First start |
|---|---|---|
| Linux | `.deb`, `.rpm` or `.AppImage` | `sudo apt install ./Dockpost_*.deb`, `sudo dnf install ./Dockpost-*.rpm`, or `chmod +x Dockpost_*.AppImage` and run it. No warning. |
| macOS | `.dmg` (Apple silicon and Intel) | Move Dockpost to Applications and open it. When macOS refuses, open *System Settings → Privacy & Security* and choose *Open Anyway*, or run `xattr -dr com.apple.quarantine /Applications/Dockpost.app`. |
| Windows | `.msi` or `-setup.exe` | When SmartScreen warns, choose *More info*, then *Run anyway*. |

## Repository layout

| Path | What it is |
| --- | --- |
| `ui/` | The shell UI (Svelte, TypeScript, Vite): rail, command palette, design tokens |
| `crates/dockpost-app` | The desktop app (Tauri 2): window, CSP, capabilities, core commands |
| `crates/dockpost-addon` | The add-on manifest (`addon.toml`): id, version, provided and required contracts, permissions, network allowlist, UI contributions; reading and verifying add-on packages |
| `crates/dockpost-package` | `dockpost-package`, the command authors pack and sign their add-ons with, and that checks the registry's index |
| `registry/` | The add-on registry's index, changed by pull request and checked by CI |
| `crates/dockpost-model` | The provider-neutral mail model: accounts, mailboxes, threads, emails, attachments |
| `crates/dockpost-cache` | The local SQLite cache of the mail model, with versioned migrations |
| `crates/dockpost-jmap` | Sans-IO JMAP client for mail: session discovery, requests with result references, mailboxes, email summaries and `/changes` for incremental sync, and the mapping to the model |
| `crates/dockpost-core` | The core: accounts, credentials in the OS keychain, OAuth, sync, and the add-on host that runs provider components in wasmtime |
| `crates/dockpost-jmap-provider` | The built-in JMAP provider, a WebAssembly component (`wasm32-wasip2`) that the core builds and embeds |
| `crates/dockpost-test-provider` | A deliberately misbehaving provider component for the add-on host's limit tests |
| `wit/` | The contract between the core and provider components, as WIT interfaces (`dockpost:provider`) |
| `packages/sdk` | `@dockpost/sdk`, what add-on views use to reach the core: typed calls, events and design tokens over a MessagePort |
| `addons/` | The built-in add-ons, each with its `addon.toml`; `npm run build` builds them into `dist-addons/`, which the app embeds |
| `packages/components` | `@dockpost/components`, Svelte components for add-on views, styled by the design tokens |
| `addons/mail-classic` | The default mail view, filling the `mail.view` slot through the SDK only: folders (reorder, hide and pick icons under "Edit"), message list, reading pane, writing and replying (C, R) with drafts and an outbox, archive with undo, turning an email into an event or task through other views' actions, keyboard shortcuts (J/K, E, Z, U, S, F) |
| `addons/calendar` | The default calendar view, filling the `calendar.view` slot through the SDK only: day and week view with an all-day row, overlapping events side by side and the current time; calendars of every account shown or hidden; creating, editing and removing events, one occurrence or the whole series; keyboard shortcuts (T, J/K, N, D, W) |
| `examples/today` | A sample outside add-on, built from the packed SDK packages only: today's events and the tasks due |
| `examples/notebook` | A sample provider add-on: task lists kept in its own database, no server needed |
| `addons/tasks` | The default tasks view, filling the `tasks.view` slot through the SDK only: tasks due today across lists, every list of every account, adding, completing, starring and editing tasks (title, notes, due day), keyboard shortcuts (N, T, J/K, X, E) |


## Writing add-ons

[docs/addons](docs/addons/README.md) is the guide for add-on authors: the manifest,
permissions, the sandbox, a view's lifecycle, packaging and signing. Alongside it are
the [SDK reference](docs/addons/sdk.md) and [Writing a provider](docs/addons/providers.md).

Settings installs a package from a file, or from the add-on registry under
*Available add-ons*. [`registry/`](registry) holds the registry's index and how
to list an add-on there.

Two examples go with the guide: [`examples/today`](examples/today), a view
built only from `@dockpost/sdk` and `@dockpost/components`, and
[`examples/notebook`](examples/notebook), a provider. `scripts/build-example.sh`
builds both the way an outside author would and signs them with a key made for
that build, into `dist-examples/`.

Install a package under Settings → Add-ons → "Install from file…". Dockpost shows what
the add-on asks for and installs it only once you agree; an update asks again
only when it asks for more or is signed by another key. An unsigned package
installs only after a warning. Removing an add-on deletes its settings and its
database; a provider can be removed once no account uses it.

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
cargo test -p dockpost-core --test stalwart -- --ignored
docker rm -f dockpost-stalwart   # when done
```

The end-to-end tests in `e2e/` drive a build of the app through its UI with
WebDriver, headless and in a throwaway session (own X server, D-Bus, keyring and
data folders). On Linux they need `tauri-driver` (`cargo install tauri-driver --locked`),
WebKitWebDriver (`webkit2gtk-driver`), `xvfb-run` and `gnome-keyring`:

```sh
npm run e2e
```

The mail scenarios run only when `DOCKPOST_E2E_STALWART=1` is set and the
Stalwart test server above is up. CI runs the Stalwart and end-to-end jobs on every
pull request and push to `main`, with the mail scenarios on.

## Releasing

Releases are built by `.github/workflows/release.yml` from a version tag:

1. Set the version in the root `Cargo.toml` (`[workspace.package]`), run `cargo build`
   so `Cargo.lock` follows, and commit both.
2. Tag the commit and push the tag; the tag must be `v` plus that version:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The workflow builds on Linux, macOS and Windows and attaches the installers to a
   draft release. Install each one on its system and start it.
4. Once all three builds have finished, write the release notes and publish the draft;
   a build that finishes after publishing puts its files into a new draft instead. Installed copies offer the update
   from then on; the workflow signs it with the updater key from the Actions secrets
   ([docs/updates.md](docs/updates.md)).

The SDK packages `@dockpost/sdk` and `@dockpost/components` are published to npm by
`.github/workflows/npm.yml`, with provenance, from a tag `sdk-v` plus their version.
Both packages carry the same version, which follows the SDK contract
([docs/addons/versioning.md](docs/addons/versioning.md)). npm trusts this workflow as
the packages' publisher (trusted publishing), so no token is stored:

```sh
git tag sdk-v1.0.0
git push origin sdk-v1.0.0
```

## Licence

[MPL-2.0](LICENSE). Add-ons talk to Dockpost only through its contracts, so
they may use any licence.
