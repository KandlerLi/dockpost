# Versioning

From 1.0, an add-on written against a contract keeps working in every later Dockpost
with the same major version of that contract. This page says what each contract
covers, what counts as a breaking change, and how new features arrive.

## The contracts

| Contract | Version | Covers |
|---|---|---|
| `mail.store`, `calendar.store`, `tasks.store` | 1.0.0 | What views get for each kind of data: the SDK's `mail`, `calendar` and `tasks` calls, their `*.synced` events, and the permissions that guard them. A view states the versions it needs in `requires`. |
| `@dockpost/sdk` | 1.0.0 | Everything else a view uses: `connect`, `language`, `storage`, `shell`, `actions`, the other events, the design tokens, `DockpostError` and its codes, and the sandbox. The npm packages `@dockpost/sdk` and `@dockpost/components` carry this version; a package patch release such as 1.0.1 changes no contract. |
| `dockpost:provider` | 1.0.0 | The provider interface in [`wit/provider.wit`](../../wit/provider.wit): its worlds, the interfaces the core provides (`http`, `database`) and those a provider exports. |
| `addon.toml` | the app's | The manifest format and the permission names. |

Dockpost refuses an add-on whose `requires` names a contract or a version range it
does not serve. A provider's contract version is in its component, which names the
`dockpost:provider` version it was built against.

## Breaking changes

A breaking change raises the major version. For each contract, breaking means:

- **Store contracts and the SDK:** removing or renaming a call, event, field, design
  token or error code; changing a type or what a value means; making something
  optional required; asking a stronger permission for an existing call.
- **The provider interface:** any change to an existing function or type. The component
  model checks types exactly, so even one new field in a record or one new case in a
  variant breaks every component built before it.
- **The manifest:** removing or renaming a field or a permission, or refusing a value
  that was accepted.

## How new features arrive

New features arrive in minor versions, in ways that leave existing add-ons working:

- **Views:** new calls, new events, new optional parameters, and new fields in what
  calls return. A view ignores fields and events it does not know. A string with a fixed
  set of values, such as a mailbox `role`, may gain values: treat one you do not know
  like `null`.
- **Providers:** new functions in the interfaces the core provides, such as a binary
  body in `http`. New things a provider serves arrive as new interfaces it may export,
  in new worlds; the core asks only components that export them. Existing interfaces
  and records never change.
- **Manifest:** new optional fields and new permissions. An older Dockpost refuses a
  manifest with a field it does not know, so an add-on that uses one also requires the
  contract version that brought it.

A view that uses something added in a minor version requires that version, such as
`"calendar.store ^1.2"`, so an older Dockpost refuses it instead of failing at run time.

## Deprecation

A part that is to go away is marked deprecated in these docs, in the SDK's types and in
`provider.wit`, and keeps working until the next major version. A major release lists
everything it removes.
