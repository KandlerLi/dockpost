import type { CalendarEvent, EventDetails, Recurrence } from "@stillpost/sdk";

/** Midnight, local time, on the day of `date`. */
export function startOfDay(date: Date): Date {
  const day = new Date(date);
  day.setHours(0, 0, 0, 0);
  return day;
}

/** Calendar days, so a day across a daylight-saving change still starts at midnight. */
export function addDays(date: Date, days: number): Date {
  const moved = new Date(date);
  moved.setDate(moved.getDate() + days);
  return moved;
}

/** The Monday the week of `date` starts on. */
export function startOfWeek(date: Date): Date {
  const day = startOfDay(date);
  return addDays(day, -((day.getDay() + 6) % 7));
}

const pad = (n: number) => String(n).padStart(2, "0");

/** A local date as `2026-12-24`. */
export function isoDate(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** A local time of day as `09:30`. */
export function isoTime(date: Date): string {
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** Local midnight on a date such as `2026-12-24`. */
export function parseDate(text: string): Date {
  const [year = 0, month = 1, day = 1] = text.split("-").map(Number);
  return new Date(year, month - 1, day);
}

/** Where an event starts and ends in local time; all-day events at local midnight. */
export function bounds(event: CalendarEvent): { start: Date; end: Date } {
  if (event.allDay) return { start: parseDate(event.start), end: parseDate(event.end) };
  return { start: new Date(event.start), end: new Date(event.end) };
}

/** The all-day events that cover `day`. */
export function allDayOn(events: CalendarEvent[], day: Date): CalendarEvent[] {
  return events.filter((event) => {
    if (!event.allDay) return false;
    const { start, end } = bounds(event);
    return start <= day && end > day;
  });
}

/** A timed event's part on one day: minutes from midnight, and its column among overlaps. */
export interface Placed {
  event: CalendarEvent;
  top: number;
  height: number;
  column: number;
  columns: number;
}

/** The shortest an event is drawn, so a zero-length one can still be clicked. */
const MIN_MINUTES = 20;

/** Lays out the timed events on `day`: overlapping ones side by side, each group as wide as the day. */
export function layoutDay(events: CalendarEvent[], day: Date): Placed[] {
  const from = startOfDay(day);
  const to = addDays(from, 1);
  const minutes = (date: Date) => (date.getTime() - from.getTime()) / 60_000;
  const pieces = events
    .filter((event) => !event.allDay)
    .map((event) => ({ event, ...bounds(event) }))
    .filter(({ start, end }) => start < to && (end > from || (end.getTime() === start.getTime() && start >= from)))
    .map(({ event, start, end }) => {
      const top = Math.max(0, minutes(start));
      const bottom = Math.min(minutes(to), Math.max(minutes(end), top + MIN_MINUTES));
      return { event, top, bottom };
    })
    .sort((a, b) => a.top - b.top || b.bottom - a.bottom);

  const placed: Placed[] = [];
  let group: Placed[] = [];
  let columnEnds: number[] = [];
  let groupEnd = -1;
  const close = () => {
    for (const piece of group) piece.columns = columnEnds.length;
    group = [];
    columnEnds = [];
  };
  for (const { event, top, bottom } of pieces) {
    if (top >= groupEnd) close();
    let column = columnEnds.findIndex((end) => end <= top);
    if (column === -1) column = columnEnds.push(bottom) - 1;
    else columnEnds[column] = bottom;
    const piece = { event, top, height: bottom - top, column, columns: 1 };
    group.push(piece);
    placed.push(piece);
    groupEnd = Math.max(groupEnd, bottom);
  }
  close();
  return placed;
}

/** A calendar's key across accounts, as one string for a form's select. */
export const calendarKey = (account: string, id: string) => JSON.stringify([account, id]);

export function parseCalendarKey(key: string): { account: string; id: string } {
  const [account = "", id = ""] = JSON.parse(key) as string[];
  return { account, id };
}

/** What the event form edits; dates and times are local. */
export interface Draft {
  calendar: string;
  title: string;
  allDay: boolean;
  date: string;
  start: string;
  /** For all-day events, the last day it covers. */
  endDate: string;
  end: string;
  location: string;
  description: string;
  repeat: "" | Recurrence["frequency"];
}

/** The form for an existing event, or for a new hour-long one at `slot`. */
export function draftFor(event: CalendarEvent | null, slot: Date, calendar: string): Draft {
  if (!event) {
    const end = new Date(slot.getTime() + 3_600_000);
    return {
      calendar,
      title: "",
      allDay: false,
      date: isoDate(slot),
      start: isoTime(slot),
      endDate: isoDate(end),
      end: isoTime(end),
      location: "",
      description: "",
      repeat: "",
    };
  }
  const { start, end } = bounds(event);
  const last = event.allDay ? addDays(end, -1) : end;
  return {
    calendar: calendarKey(event.account, event.calendar),
    title: event.title,
    allDay: event.allDay,
    date: isoDate(start),
    start: isoTime(start),
    endDate: isoDate(last),
    end: isoTime(end),
    location: event.location,
    description: event.description,
    repeat: "",
  };
}

/** The form as the core takes it, or the key of what is wrong with it. */
export function detailsOf(draft: Draft, timeZone: string): { account: string; event: EventDetails } | { invalid: string } {
  const { account, id } = parseCalendarKey(draft.calendar);
  let start: string;
  let end: string;
  if (draft.allDay) {
    if (draft.endDate < draft.date) return { invalid: "form.endBeforeStart" };
    start = draft.date;
    end = isoDate(addDays(parseDate(draft.endDate), 1));
  } else {
    const from = new Date(`${draft.date}T${draft.start}`);
    const to = new Date(`${draft.endDate}T${draft.end}`);
    if (Number.isNaN(from.getTime()) || Number.isNaN(to.getTime())) return { invalid: "form.badTime" };
    if (to <= from) return { invalid: "form.endBeforeStart" };
    start = from.toISOString();
    end = to.toISOString();
  }
  const event: EventDetails = {
    calendar: id,
    title: draft.title.trim(),
    location: draft.location.trim(),
    description: draft.description.trim(),
    allDay: draft.allDay,
    start,
    end,
    timeZone,
  };
  if (draft.repeat) event.recurrence = { frequency: draft.repeat };
  return { account, event };
}
