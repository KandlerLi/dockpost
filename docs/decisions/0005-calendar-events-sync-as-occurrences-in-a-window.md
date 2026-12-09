# 5. Calendar events sync as occurrences in a window

- Status: accepted
- Date: 2026-12-09

## Context

Calendar views show occurrences: the Monday instance of a weekly meeting,
moved to 10:00 this week only, cancelled next week. Turning a recurring event
into occurrences means applying its recurrence rules, overrides and
exclusions in the event's time zone, across daylight-saving changes. That is
the hardest part of calendaring to get right.

Both phase 3 backends already do it:

- JMAP for Calendars (draft-ietf-jmap-calendars) expands recurring events in
  `CalendarEvent/query` for a time range; Stalwart limits one range to 365
  days by default.
- Microsoft Graph's `calendarView` returns the occurrences in a range, and
  `calendarView/delta` keeps them current.

The alternative is for the core to keep master events and expand them itself,
which needs a recurrence engine (RFC 5545 rules on JSCalendar objects, time
zones, overrides) on top of what both servers provide.

## Decision

Providers serve **occurrences within a window** the core names, and the core
caches those occurrences as they are.

- The window runs from 60 days before the start of the current month to 305
  days after it: 365 days, the longest range Stalwart expands by default. It
  moves once a month; a provider whose stored state belongs to another window
  starts that window from scratch.
- Every occurrence is its own event in the model, with the ID of its series
  where it has one. A view never sees recurrence rules.
- Changing or removing an event names its scope: this occurrence, or the
  whole series. Creating an event may give a simple recurrence (daily,
  weekly, monthly, yearly, every n, until a date or a number of times), which
  the provider turns into its own format.
- Writes go to the provider directly, followed by a calendar sync. Mail's
  offline outbox is not repeated for calendars yet.

## Consequences

- No recurrence engine in the core; each provider maps its server's own
  expansion.
- A view cannot show occurrences outside the window, such as a birthday two
  years ahead. If that matters, the core can ask for another window on demand.
- Editing "this and all following occurrences" is not offered: it splits a
  series, which both servers model differently. It can come later as a third
  scope.
- Offline, the calendar is read-only until the provider is reachable again.
