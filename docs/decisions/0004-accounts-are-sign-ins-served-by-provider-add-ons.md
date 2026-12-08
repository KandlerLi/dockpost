# 4. Accounts are sign-ins, served by provider add-ons

- Status: accepted
- Date: 2026-12-08

## Context

Phase 1 signs in to JMAP servers only, and the first account form asks for
"a JMAP account". The data model names providers in a closed enum
(`Jmap | Graph`). That does not cover what Stillpost has to support:

- mail over other protocols (Outlook.com through Microsoft Graph in phase 2,
  IMAP through a third-party provider later);
- one account offering several things at once, such as mail, calendars and
  contacts from the same server;
- add-ons for services that are not mail at all, such as a budgeting or
  ticketing service, which still need a sign-in and a safe place for its
  token.

## Decision

An **account** is a sign-in: where to connect, the credentials (held by the
core in the OS keychain), and the provider add-on that serves it. What an
account offers is decided by its provider, not by the account.

- **Providers are add-ons**, identified by their add-on ID. The model's
  `Provider` enum becomes that ID, so third parties can ship providers on
  the same terms as the built-in JMAP and Graph providers.
- **A provider declares how to sign in** in its manifest: which fields to
  ask for (address, server, username), which flows the core runs (password,
  OAuth in the system browser), and how the core discovers the server for an
  address. The core renders the form and runs the flow; the add-on never
  receives a credential.
- **Account setup starts from the address**, or from a service picked in a
  list of installed providers. The core asks each provider whether it can
  serve the address (JMAP `.well-known`, known domains such as outlook.com)
  and offers the matches.
- **One account, several contracts.** After sign-in the provider reports
  which contracts the account offers (`mail.store`, `calendar.store`,
  `contacts.store`, or a provider's own contract). The user chooses which to
  use. Modules take data from every account that offers their contract,
  whichever provider serves it.
- **Non-mail services use the same path.** An add-on for such a service
  provides its own contract and is its own provider; its accounts appear in
  the same account list.

## Consequences

- The account list is provider-neutral: no protocol names in the UI unless a
  provider chooses to show one.
- `stillpost-model` replaces the `Provider` enum with the provider's add-on
  ID, and the cache stores the contracts each account offers and which of
  them are enabled.
- The manifest gains an account contribution, validated by
  `crates/stillpost-addon`.
- Removing a provider add-on still requires removing or reassigning its
  accounts first, as the lifecycle rules already state.
- Until the add-on host exists (#7), the built-in providers implement this in
  the core; the phase 1 JMAP-only form is replaced when account setup
  becomes provider-neutral (#15).
