import type { CalendarEvent } from "@stillpost/sdk";
import { describe, expect, it } from "vitest";

import { allDayOn, calendarKey, detailsOf, draftFor, layoutDay, startOfWeek } from "./time";

const at = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute);

function event(id: string, start: Date | string, end: Date | string): CalendarEvent {
  const allDay = typeof start === "string";
  return {
    account: "a1",
    id,
    calendar: "c1",
    series: null,
    title: id,
    location: "",
    description: "",
    allDay,
    start: typeof start === "string" ? start : start.toISOString(),
    end: typeof end === "string" ? end : end.toISOString(),
    timeZone: allDay ? null : "Europe/Berlin",
    busy: true,
  };
}

describe("the calendar's time logic", () => {
  it("starts weeks on Monday", () => {
    expect(startOfWeek(at(13, 15))).toEqual(at(7, 0)); // Sunday 13 December
    expect(startOfWeek(at(14, 0))).toEqual(at(14, 0));
  });

  it("puts overlapping events side by side and the rest full width", () => {
    const day = at(14, 0);
    const placed = layoutDay(
      [
        event("a", at(14, 9), at(14, 11)),
        event("b", at(14, 10), at(14, 12)),
        event("c", at(14, 11), at(14, 12)),
        event("d", at(14, 14), at(14, 15)),
        event("other day", at(15, 9), at(15, 10)),
      ],
      day,
    );

    const view = Object.fromEntries(placed.map((p) => [p.event.id, [p.top, p.height, p.column, p.columns]]));
    expect(view).toEqual({
      a: [540, 120, 0, 2],
      b: [600, 120, 1, 2],
      c: [660, 60, 0, 2],
      d: [840, 60, 0, 1],
    });
  });

  it("cuts an event across midnight at the day's edges", () => {
    const night = event("night", at(14, 22), at(15, 2));

    expect(layoutDay([night], at(14, 0)).map((p) => [p.top, p.height])).toEqual([[1320, 120]]);
    expect(layoutDay([night], at(15, 0)).map((p) => [p.top, p.height])).toEqual([[0, 120]]);
  });

  it("shows all-day events on every day they cover, end excluded", () => {
    const holiday = event("holiday", "2026-12-24", "2026-12-27");

    expect(allDayOn([holiday], at(26, 0))).toHaveLength(1);
    expect(allDayOn([holiday], at(27, 0))).toHaveLength(0);
  });

  it("turns the form into event details and back", () => {
    const key = calendarKey("a1", "c1");
    const draft = { ...draftFor(null, at(14, 9), key), title: " Dentist ", repeat: "weekly" as const };

    const result = detailsOf(draft, "Europe/Berlin");

    expect(result).toEqual({
      account: "a1",
      event: {
        calendar: "c1",
        title: "Dentist",
        location: "",
        description: "",
        allDay: false,
        start: at(14, 9).toISOString(),
        end: at(14, 10).toISOString(),
        timeZone: "Europe/Berlin",
        recurrence: { frequency: "weekly" },
      },
    });
    const holiday = draftFor(event("h", "2026-12-24", "2026-12-27"), at(14, 9), key);
    expect([holiday.date, holiday.endDate]).toEqual(["2026-12-24", "2026-12-26"]);
    expect(detailsOf(holiday, "Europe/Berlin")).toMatchObject({ event: { start: "2026-12-24", end: "2026-12-27" } });
    expect(detailsOf({ ...draft, end: "08:00" }, "Europe/Berlin")).toEqual({ invalid: "form.endBeforeStart" });
  });
});
