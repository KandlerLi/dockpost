# Today: an example add-on

A view with today's events and the tasks due, built only on the published
packages `@stillpost/sdk` and `@stillpost/components`. Use it as a starting point
for an add-on of your own.

```sh
npm install
npm run build
stillpost-package keygen author.key   # once; then add the printed key line to addon.toml
stillpost-package pack dist --key author.key
```

Then install `org.example.today-0.1.0.zip` in Stillpost under Settings → Add-ons →
"Install from file…". `addon.toml` says what the add-on provides and asks for; see
the main README's "Add-on manifest" and "Add-on packages".
