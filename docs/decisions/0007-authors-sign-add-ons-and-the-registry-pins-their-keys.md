# 7. Authors sign add-ons, and the registry pins their keys

- Status: accepted
- Date: 2026-12-10

## Context

Add-ons install from package files today, trusted on the user's word alone.
Phase 4 adds signed packages (#40) and a registry to install and update from
(#41). Both need answers first: who runs the registry, who holds which keys,
and what a signature promises.

Dockpost has a single maintainer for now, and the repository is not public
yet. Whatever is decided has to work at that size and survive the project
growing.

## Decision

**The registry** is a Git repository next to Dockpost's own, run by the
Dockpost maintainers: today one person, who reviews and merges submissions.
It moves into a GitHub organization together with Dockpost when the project
goes public or gains co-maintainers. Its index is JSON, changed only by pull
request, served over HTTPS, and validated by CI on every change.

**Authors sign their own packages.** Each author has an Ed25519 key pair in
minisign's format; Dockpost verifies with a small, audited implementation
(`minisign-verify`, MIT). A signature promises that the package is unchanged
and comes from the holder of that key. It does not promise that anyone
reviewed the code.

- The signature is a file in the package, `signature.minisig`, over a digest
  of every other file: each path and its content, sorted by path. A package
  stays one file, and an install from a file needs nothing beside it.
- The manifest names the author's public key (`key`). A signature that does
  not verify against it refuses the package.
- The registry pins the key per add-on ID: its index entry names the key, and
  the package's must match. The first listing of an ID pins it.
- The app pins the key of every installed add-on as well. An update signed by
  another key, from a file or from the registry, is shown like a new add-on,
  with the key change named.
- Unsigned packages still install from a file, after a warning. The registry
  lists signed packages only.

**The project signs no add-ons.** No key held by the maintainers can vouch for
someone else's code, so no single key compromises every add-on.

**"Verified"** is a field per version in the index, set by a reviewed pull
request after a maintainer has read that version. It is as trustworthy as the
registry repository; it adds no key.

**Lost and stolen keys.** An author who loses a key makes a new one and opens a
pull request that changes the pinned key; the maintainers check the request
through the add-on's source repository or the author's account before merging.
A stolen key goes into the index's list of revoked keys: the app then refuses
packages signed with it and warns about installed add-ons that carry it.

Release signing is separate: operating-system code signing (#35) and the
updater's key (#36) sign Dockpost itself, not add-ons.

Until Dockpost goes public, the registry is the folder `registry/` in
Dockpost's own repository (decided 2026-12-10): a private repository of its own
would be as unreadable to the app, and a folder needs no extra setup. It moves
out when the project does.

Amended 2026-12-11: the project is public, and the registry stays in `registry/`.
Released apps read the index from that address, so a move needs an app release and
a forwarding index at the old one. A handful of add-ons does not justify that yet; a
repository of its own becomes worth it with outside maintainers or many listings.

## Consequences

- Authors manage one small key each; signing is one command, documented with
  the SDK (#42).
- The app pins keys locally, so a compromised registry cannot push an update
  under a new key to existing users unnoticed. New installs trust the
  registry's pinned key; the registry repository is protected accordingly
  (required reviews, two-factor sign-in for maintainers).
- A first install from a file trusts the key the package names. The pin
  protects updates, not the first contact.
- Packages carry their signature, so the format in #31 gains one reserved file
  name; older unsigned packages keep installing with the warning.
- Sigstore's keyless signing was considered: no keys to lose, but verifying it
  needs its trust root and much more code. It can be added beside minisign
  later without changing the registry's model.
