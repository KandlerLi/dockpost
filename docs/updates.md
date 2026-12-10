# Updates

Stillpost looks for a new release when it starts, shows it in a notice, and installs it
only after the user agrees. *Settings → Look for new versions at start* turns the check
off.

## How it works

- The app reads `latest.json` from the newest published release:
  `https://github.com/KandlerLi/stillpost/releases/latest/download/latest.json`. Draft
  releases are not "latest", so nothing is offered before a release is published.
- `latest.json` names the new version and, for each system, the package to download and
  its signature. The app checks the signature against the public key in
  `crates/stillpost-app/tauri.conf.json` (`plugins.updater.pubkey`) before installing.
  A package that does not match is refused, and the installed version keeps running.
- On Linux only the AppImage updates itself. `.deb` and `.rpm` installs update through a
  new package from the releases page.
- macOS and Windows warn about each update until the builds are signed
  ([#35](https://github.com/KandlerLi/stillpost/issues/35)).

## The updater key

The updater key is a minisign key pair of its own, separate from code signing (#35) and
from add-on keys. The release workflow signs with the secret key; every installed copy
of Stillpost trusts the public key it was built with.

- The secret key and its password are the repository's Actions secrets
  `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Keep a copy
  offline as well: GitHub does not show a secret again.
- `crates/stillpost-app/tauri.release.conf.json` turns on the updater packages for
  release builds only, so local builds need no key.
- A new key pair comes from `npx tauri signer generate -w <file>`. Before the first
  release it can be replaced freely: put the new public key into `tauri.conf.json`.

## A lost or leaked key

**Lost:** releases can no longer be signed with the key that installed copies trust, so
those copies cannot update anymore. Generate a new key pair, put its public key into
`tauri.conf.json`, and release. Users install that release by hand from the releases
page once; it updates itself from then on. Say so in its release notes.

**Leaked:** whoever holds the key can sign packages that installed copies accept, if
they can also serve them a `latest.json`, such as by taking over the repository's
releases. Replace the key as for a lost one, rotate the Actions secrets, and tell users
to install the new release by hand.
