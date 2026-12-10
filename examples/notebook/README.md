# Notebook, an example provider

A provider add-on as small as one gets: it serves `tasks.store` from its own
database instead of a server, so it runs without one. Read it next to
[docs/addons/providers.md](../../docs/addons/providers.md).

Build it, then install `dist-examples/org.example.notebook.zip` in Settings and
add the account `you@notebook.example` with any password:

```sh
scripts/build-example.sh
```
