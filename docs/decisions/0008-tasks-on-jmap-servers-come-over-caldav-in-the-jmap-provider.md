# 8. Tasks on JMAP servers come over CalDAV, in the JMAP provider

- Status: accepted
- Date: 2026-12-10

## Context

The tasks module reads `tasks.store`. Outlook.com serves it through Microsoft To Do
(#29). JMAP servers would serve it through JMAP for Tasks, but Stalwart (tested with
v1.2.4) does not offer that capability. It does keep tasks: as VTODOs in its CalDAV
calendars, on the same host as its JMAP API and behind the same credentials (#34).

Two places could serve them: a route inside the JMAP provider, or a separate CalDAV
provider add-on.

## Decision

**The JMAP provider serves `tasks.store` over CalDAV**, on the account's own origin.

- At sign-in it asks `/.well-known/caldav` for the calendar home. If a calendar there
  takes VTODOs, the account offers `tasks.store` next to mail and calendars.
- Each calendar that takes VTODOs is a task list; each VTODO in it is a task, with
  its title, notes, due day, completion and priority 1 to 4 as important.
- Writes change only those properties and keep everything else in the VTODO, such as
  alarms. A change carries the task's ETag, so a task changed on another device is not
  overwritten.
- A server that offers JMAP for Tasks should be served through it instead, with CalDAV
  kept for servers that do not. No server to test against offers it yet, so that part
  waits; see #48.

## Consequences

- One account, one sign-in, one set of credentials. The core already attaches them to
  requests to the account's origin, so CalDAV needs no new permission.
- A separate CalDAV provider would have meant a second account for the same server,
  signed in twice, and the account list showing the server twice.
- The JMAP provider grows an XML and iCalendar layer. It covers the VTODO properties
  the contract needs, not iCalendar in general.
- Every sync reads every task. That is fine for personal task lists; the
  `sync-collection` report can replace it if lists grow large.
- Accounts signed in before this change offer tasks after signing in again.
