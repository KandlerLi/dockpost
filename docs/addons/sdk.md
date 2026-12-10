# `@stillpost/sdk` reference

Every call and event a view has. The types named here are exported by the package,
whose source ([`packages/sdk/src/index.ts`](../../packages/sdk/src/index.ts)) carries
their fields and comments. Times are RFC 3339 strings, days are `YYYY-MM-DD`.

A test (`packages/sdk/src/reference.test.ts`) fails when a call or event is missing here,
or when this page names one the SDK does not have.

Every call returns a promise. A refused call rejects with a `StillpostError`, which has
`code`, `values` and an English `message`. The codes a view is most likely to meet:

| Code | Meaning |
|---|---|
| `not-permitted` | The manifest lacks the call's permission. |
| `invalid-params` | The parameters do not have the expected shape. |
| `unknown-account` | No such account, or it was removed. |
| `unreachable`, `network` | The server could not be reached; the call may succeed later. |
| `unauthorized` | The server rejected the account's sign-in; the user signs in again. |
| `shell` | The shell refused the call itself, such as an action that does not exist. |

## Starting

### connect()

`connect(win = window): Promise<Stillpost>`. Announces the view to the shell and
resolves with the client once the shell connects. Call it once, at start.

### language

`stillpost.language: string`. The language to show, one of the manifest's `languages`.
A `language` event says when it changes.

## mail

Mail of every account that offers it. Each call needs the permission shown.

### mail.accounts()

`(): Promise<Account[]>` · `mail:read`. The accounts with mail: `id`, `name`, `server`.

### mail.mailboxes()

`(account: string): Promise<Mailbox[]>` · `mail:read`. An account's folders with their
`role` (`inbox`, `archive`, `drafts`, `sent`, `junk`, `trash` or null), counts and order.

### mail.emails()

`(page: EmailPage): Promise<Email[]>` · `mail:read`. One page of a mailbox, newest first:
`{ account, mailbox, offset?, limit? }`.

### mail.message()

`(ref: EmailRef): Promise<RenderedMessage | null>` · `mail:read`. The message rendered
and sanitized. Load its `url` into an iframe with `sandbox=""`. `remoteBlocked` says
that remote images were left out. Null if the server no longer has the message.

### mail.allowRemoteContent()

`(ref: EmailRef): Promise<void>` · `mail:write`. Loads remote images in messages from
this email's sender from now on.

### mail.update()

`(update: EmailUpdate): Promise<void>` · `mail:write`. Moves an email or sets its flags,
on the server and in the cache. `mailboxes` replaces the set, so moving to the archive
is the current set without the source, plus the archive.

### mail.drafts()

`(account: string): Promise<Draft[]>` · `mail:read`. Drafts on this device, newest first.

### mail.saveDraft()

`({ account, draft?, message }): Promise<{ id }>` · `mail:write`. Keeps a draft on this
device at once and saves it to the server when reachable. Pass `draft` to update one.

### mail.discardDraft()

`({ account, draft }): Promise<void>` · `mail:write`. Removes a draft here and on the
server.

### mail.send()

`({ account, draft }): Promise<{ queued }>` · `mail:send`. Sends a saved draft. `queued`
means it waits in the outbox, for example while offline; it goes out exactly once when
the server is back.

### mail.outbox()

`(account: string): Promise<QueuedMessage[]>` · `mail:read`. Messages waiting to be
sent. A `failed` one was refused and waits for the user.

### mail.retrySend()

`({ account, id }): Promise<void>` · `mail:send`. Tries a refused message again.

### mail.editSend()

`({ account, id }): Promise<void>` · `mail:write`. Turns a refused message back into a
draft.

## calendar

Calendars of every account that offers them. Events reach about a year around today
([ADR 5](../decisions/0005-calendar-events-sync-as-occurrences-in-a-window.md)); recurring events arrive as their occurrences.

### calendar.calendars()

`(): Promise<Calendar[]>` · `calendar:read`. With `color`, `isDefault` and `readOnly`.

### calendar.events()

`({ from, to }): Promise<CalendarEvent[]>` · `calendar:read`. The occurrences
overlapping the range, at most 62 days. Timed events have instants, all-day events have
days; `end` is not included. `series` links an occurrence to its series.

### calendar.create()

`({ account, event: EventDetails }): Promise<{ id }>` · `calendar:write`. With
`recurrence` for a series.

### calendar.update()

`({ account, id, event: EventDetails, scope? }): Promise<void>` · `calendar:write`.
`scope` is `occurrence` (the default) or `series`.

### calendar.remove()

`({ account, id, scope? }): Promise<void>` · `calendar:write`.

## tasks

Task lists and tasks of every account that offers them.

### tasks.lists()

`(): Promise<TaskList[]>` · `tasks:read`.

### tasks.tasks()

`(query?: { includeDone? }): Promise<Task[]>` · `tasks:read`. Open tasks by due day; with
`includeDone`, the finished ones after them.

### tasks.create()

`({ account, task: TaskDetails }): Promise<{ id }>` · `tasks:write`. `task.list` names
the list. Pass the user's `timeZone` for servers that keep a due day as a moment.

### tasks.update()

`({ account, id, task: TaskDetails }): Promise<void>` · `tasks:write`. A task stays in
its list.

### tasks.remove()

`({ account, id }): Promise<void>` · `tasks:write`.

## storage

This add-on's own settings, kept by the core and seen by no other add-on. No
permission needed.

### storage.get()

`<T>(key: string): Promise<T | null>`. The JSON value under `key`, or null.

### storage.set()

`(key: string, value: unknown): Promise<void>`. Null removes the key. At most 1000 keys
and 1 MiB in all.

## shell

### shell.commands()

`(commands: Command[]): Promise<void>`. Replaces this view's entries in the command
palette: `{ id, title, shortcut? }`, at most 50. A run arrives as a `command` event;
`shortcut` is only shown.

## actions

What other views offer to do with data. See
[Actions between views](README.md#actions-between-views).

### actions.list()

`(kind: "email"): Promise<Action[]>`. Actions of other views that take `kind`, titled in
the user's language: `{ addon, id, title }`.

### actions.invoke()

`(action: { addon, id }, data: EmailData): Promise<void>`. Shows the target view and
hands it the data as an `action` event. The data must have the kind's fields and stay
under 64 KiB as JSON.

## Events

`stillpost.on(name, listener)` subscribes and returns a function that unsubscribes.

### mail.synced

`{ account, error }`. An account's mail finished a sync; `error` is null when it
succeeded. Load again.

### calendar.synced

`{ account, error }`. The same for calendars.

### tasks.synced

`{ account, error }`. The same for tasks.

### command

`{ id }`. The user ran one of this view's palette commands.

### language

`{ language }`. The user chose another language, already resolved against the
manifest's `languages`.

### action

`{ id, data }`. Another view invoked one of this view's manifest actions. The shell
already shows this view.

## Helpers

### translate()

`translate(catalogs, language): (key, params?) => string`. Looks `key` up in `language`,
then in English, then gives the key back. `{name}` is replaced from `params`; a numeric
`params.count` picks `key.one`, `key.other`, … where the catalog has them.

### resolveLanguage()

`resolveLanguage(wanted, available): string`. The same tag, else its base language,
else `en`.

### errorText()

`errorText(t, error): string`. The catalog's `error.<code>` with the error's values,
else the English message the error carries.

### emailNote()

`emailNote(email: EmailData): string`. The senders and preview as a short note, for what
an action makes from an email.

### client()

`client(port, root?, language?): Stillpost`. A client over an already connected
`MessagePort`, for tests. Views use `connect()`.
