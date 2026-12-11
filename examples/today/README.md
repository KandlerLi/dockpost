# Today: an example add-on

A view with today's events and the tasks due, built only on the published
packages `@dockpost/sdk` and `@dockpost/components`. Use it as a starting point
for an add-on of your own.

The registry lists it as `org.dockpost.today`, signed by the Dockpost maintainers, so it
installs from Settings → Add-ons → Available add-ons too.

```sh
npm install
npm run build
dockpost-package keygen author.key   # once; then add the printed key line to addon.toml
dockpost-package pack dist --key author.key
```

Then install `org.example.today-0.1.0.zip` in Dockpost under Settings → Add-ons →
"Install from file…". `addon.toml` says what the add-on provides and asks for; see
[Writing add-ons](../../docs/addons/README.md).
