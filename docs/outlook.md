# Outlook.com app registration

Personal Outlook.com accounts sign in through Microsoft's own page. Microsoft
issues tokens only to registered apps, so the project registers one app in
Microsoft Entra ID, and every Stillpost installation uses it. Users register
nothing: they enter their address, sign in at Microsoft and consent once.

The app's client ID is in `crates/stillpost-graph-provider/addon.toml`. It is
not a secret: Stillpost is a public client and proves each sign-in with PKCE,
not with a client secret.

## The registration

| Setting | Value |
| --- | --- |
| Supported account types | Personal Microsoft accounts only (`consumers` authority) |
| Platform | Mobile and desktop applications (public client) |
| Redirect URI | `http://127.0.0.1/callback` |
| Delegated Graph permissions | `User.Read`, `Mail.ReadWrite`, `Mail.Send`, `Calendars.ReadWrite`, `Tasks.ReadWrite`, `offline_access` |
| Client secret or certificate | None |

Stillpost receives the browser's redirect on `http://127.0.0.1:<random
port>/callback`. Microsoft ignores the port of a loopback redirect URI, but the
path must match. If the portal refuses the `http` address, add it in the app's
manifest under `replyUrlsWithType` with `"type": "InstalledClient"`.

`User.Read` lets the provider read the account's ID and address from `/me`;
`offline_access` brings a refresh token, so the account keeps syncing without
signing in again. An account added before a scope joined the list keeps its
old consent: remove it and add it again to use what the new scope brings,
such as calendars or tasks.

## Registering your own

A fork that ships under another name should register its own app with the
settings above and put its client ID into the provider's manifest. A
Microsoft account needs a directory (tenant) before it can register apps; a
free Azure account creates one.
