# The add-on registry

Dockpost lists add-ons from `index.json`. The app reads it over HTTPS, shows each
add-on with what it asks for, and installs and updates through the same consent
dialog as a package file. Why it works this way: [ADR 7](../docs/decisions/0007-authors-sign-add-ons-and-the-registry-pins-their-keys.md).

The registry lives in this repository; why it has not moved out:
[ADR 7](../docs/decisions/0007-authors-sign-add-ons-and-the-registry-pins-their-keys.md).

## Listing an add-on

1. Make a key once, and put the line it prints into your `addon.toml`:

   ```sh
   dockpost-package keygen ~/.config/dockpost/author.key
   ```

2. Pack and sign each version, then publish the package anywhere it can be
   downloaded over HTTPS, such as a release of your add-on's repository:

   ```sh
   dockpost-package pack dist --key ~/.config/dockpost/author.key
   ```

3. Print the version's entry for the index:

   ```sh
   dockpost-package release org.example.notes-1.0.0.zip --url https://example.com/notes-1.0.0.zip
   ```

4. Open a pull request that adds your add-on to `addons` in `index.json`, with
   the entry under `versions`:

   ```json
   {
     "id": "org.example.notes",
     "name": "Notes",
     "description": "One line on what it does.",
     "key": "<the key from addon.toml>",
     "source": "https://example.com/notes",
     "versions": [{ "version": "1.0.0", "url": "…", "sha256": "…", "permissions": [] }]
   }
   ```

   A new version is one more entry under `versions`. Published entries never
   change: fix a version by listing a new one.

CI downloads every listed package and checks that it is the file the entry
names, signed by the listed key, and asks for exactly the listed permissions and
hosts. The first listing of an ID pins its key.

## For maintainers

- **Verified:** set `"verified": true` on a version after reading its code.
  It is the only field of a published version that may change.
- **A lost key:** the author makes a new one and opens a pull request that
  changes `key`. CI flags it; confirm the request through the add-on's source
  repository or the author's account before merging.
- **A stolen key:** add it to `revokedKeys`. The app then refuses its packages
  and warns about installed add-ons signed with it.
- **Removing an add-on** is flagged the same way; existing installs keep
  running, they only stop getting updates.
