<script lang="ts">
  import { Button, Toast } from "@stillpost/components";
  import { type Calendar, type CalendarEvent, type Command, type EmailData, emailNote, type Stillpost } from "@stillpost/sdk";
  import { onMount } from "svelte";

  import EventForm from "./EventForm.svelte";
  import { errorMessage, lang, t } from "./i18n.svelte";
  import { addDays, allDayOn, bounds, calendarKey, type Draft, draftFor, layoutDay, startOfDay, startOfWeek } from "./time";

  let { stillpost }: { stillpost: Stillpost } = $props();

  /** Pixels per hour in the time grid. */
  const HOUR = 48;
  const PALETTE = ["#3555e0", "#1f9d6b", "#d9822b", "#b04fc4", "#d64545", "#2b8fb3"];

  let calendars: Calendar[] = $state([]);
  let events: CalendarEvent[] = $state([]);
  let hidden: string[] = $state([]);
  let mode = $state<"day" | "week">("week");
  let anchor = $state(startOfDay(new Date()));
  let now = $state(new Date());
  let error: string | null = $state(null);
  let editing: { event: CalendarEvent | null; draft: Draft } | null = $state(null);
  let toast: string | null = $state(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  let scroller: HTMLElement | undefined = $state();

  const first = $derived(mode === "week" ? startOfWeek(anchor) : anchor);
  const days = $derived(Array.from({ length: mode === "week" ? 7 : 1 }, (_, i) => addDays(first, i)));
  const keyOf = (c: { account: string; id?: string; calendar?: string }) => calendarKey(c.account, c.id ?? c.calendar ?? "");
  const colors = $derived(new Map(calendars.map((c, i) => [keyOf(c), c.color ?? PALETTE[i % PALETTE.length]!])));
  const shown = $derived(events.filter((e) => !hidden.includes(calendarKey(e.account, e.calendar))));
  const colorOf = (event: CalendarEvent) => colors.get(calendarKey(event.account, event.calendar)) ?? PALETTE[0]!;

  async function load() {
    try {
      calendars = await stillpost.calendar.calendars();
      const to = addDays(first, days.length);
      events = await stillpost.calendar.events({ from: first.toISOString(), to: to.toISOString() });
      error = null;
    } catch (e) {
      error = errorMessage(e);
    }
  }

  $effect(() => {
    void first;
    void mode;
    void load();
  });

  async function toggle(calendar: Calendar) {
    const key = keyOf(calendar);
    hidden = hidden.includes(key) ? hidden.filter((k) => k !== key) : [...hidden, key];
    await stillpost.storage.set("hidden", hidden).catch((e) => (error = errorMessage(e)));
  }

  const defaultCalendar = () => {
    const writable = calendars.filter((c) => !c.readOnly);
    const pick = writable.find((c) => c.isDefault) ?? writable[0];
    return pick ? keyOf(pick) : null;
  };

  function create(slot?: Date) {
    const calendar = defaultCalendar();
    if (!calendar) {
      error = t("noCalendars");
      return;
    }
    const start = slot ?? new Date(Math.ceil(Date.now() / 1_800_000) * 1_800_000);
    editing = { event: null, draft: draftFor(null, start, calendar) };
  }

  function edit(event: CalendarEvent) {
    editing = { event, draft: draftFor(event, new Date(), keyOf(event)) };
  }

  /** A click on free space in a day column opens a new event at that half hour. */
  function pick(click: MouseEvent, day: Date) {
    if (click.target !== click.currentTarget) return;
    const minutes = Math.floor(click.offsetY / (HOUR / 2)) * 30;
    create(new Date(day.getTime() + minutes * 60_000));
  }

  function closed(done?: "saved" | "removed") {
    editing = null;
    if (!done) return;
    toast = t(`toast.${done}`);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), 4000);
    void load();
  }

  const step = (by: number) => (anchor = addDays(anchor, by * days.length));

  const actions: Record<string, { key: string; run: () => unknown }> = {
    today: { key: "T", run: () => (anchor = startOfDay(new Date())) },
    previous: { key: "K", run: () => step(-1) },
    next: { key: "J", run: () => step(1) },
    new: { key: "N", run: () => create() },
    day: { key: "D", run: () => (mode = "day") },
    week: { key: "W", run: () => (mode = "week") },
  };
  const keys: Record<string, string> = { ArrowLeft: "previous", ArrowRight: "next" };
  for (const [id, action] of Object.entries(actions)) keys[action.key.toLowerCase()] = id;

  function onkeydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey || editing) return;
    if (event.target instanceof HTMLInputElement) return;
    const id = keys[event.key];
    if (!id) return;
    event.preventDefault();
    void actions[id]?.run();
  }

  onMount(() => {
    stillpost.storage
      .get<string[]>("hidden")
      .then((stored) => (hidden = stored ?? []))
      .catch(() => {});
    const registerCommands = () => {
      const commands: Command[] = Object.entries(actions).map(([id, a]) => ({ id, title: t(`command.${id}`), shortcut: a.key }));
      stillpost.shell.commands(commands).catch((e) => (error = errorMessage(e)));
    };
    registerCommands();
    const offLanguage = stillpost.on("language", registerCommands);
    const offSync = stillpost.on("calendar.synced", () => void load());
    const offCommand = stillpost.on("command", ({ id }) => void actions[id]?.run());
    // Another view's email becomes a new event at the next half hour, saved only once confirmed.
    const offAction = stillpost.on("action", async ({ id, data }) => {
      if (id !== "create-event") return;
      if (!calendars.length) await load();
      create();
      const email = data as EmailData;
      if (editing) editing.draft = { ...editing.draft, title: email.subject, description: emailNote(email) };
    });
    const clock = setInterval(() => (now = new Date()), 60_000);
    scroller?.scrollTo({ top: 7 * HOUR });
    return () => {
      offLanguage();
      offSync();
      offCommand();
      offAction();
      clearInterval(clock);
    };
  });

  const isToday = (day: Date) => day.getTime() === startOfDay(now).getTime();
  const nowTop = $derived(((now.getTime() - startOfDay(now).getTime()) / 3_600_000) * HOUR);
  const title = $derived(
    first.toLocaleDateString(lang.current, mode === "day" ? { dateStyle: "full" } : { month: "long", year: "numeric" }),
  );
  const hourLabel = (hour: number) =>
    new Date(2000, 0, 1, hour).toLocaleTimeString(lang.current, { hour: "numeric", minute: "2-digit" });
  const timeLabel = (event: CalendarEvent) =>
    bounds(event).start.toLocaleTimeString(lang.current, { hour: "numeric", minute: "2-digit" });
</script>

<svelte:window {onkeydown} />

<div class="app">
  <aside aria-label={t("calendars")}>
    <h2>{t("calendars")}</h2>
    {#if calendars.length === 0}<p class="muted">{t("noCalendars")}</p>{/if}
    <ul>
      {#each calendars as calendar (keyOf(calendar))}
        <li>
          <label title={calendar.readOnly ? t("readOnly") : undefined}>
            <input
              type="checkbox"
              checked={!hidden.includes(keyOf(calendar))}
              onchange={() => toggle(calendar)}
              aria-label={t("calendar.toggle", { name: calendar.name })}
              style:accent-color={colors.get(keyOf(calendar))}
            />
            <span class="name">{calendar.name}</span>
          </label>
        </li>
      {/each}
    </ul>
  </aside>

  <section class="main">
    <header>
      <Button onclick={actions.today!.run} title="{t('today')} (T)">{t("today")}</Button>
      <Button variant="quiet" onclick={() => step(-1)} title="{t('previous')} (K)" aria-label={t("previous")}>‹</Button>
      <Button variant="quiet" onclick={() => step(1)} title="{t('next')} (J)" aria-label={t("next")}>›</Button>
      <h1>{title}</h1>
      <span class="modes" role="group">
        <Button variant={mode === "day" ? "primary" : "default"} onclick={() => (mode = "day")} title="{t('view.day')} (D)">{t("view.day")}</Button>
        <Button variant={mode === "week" ? "primary" : "default"} onclick={() => (mode = "week")} title="{t('view.week')} (W)">{t("view.week")}</Button>
      </span>
      <Button variant="primary" onclick={() => create()} title="{t('newEvent')} (N)">{t("newEvent")}</Button>
    </header>
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <div class="grid" style:--days={days.length} style:--hour="{HOUR}px" aria-label={t("grid")}>
      <div class="row heads">
        <span class="gutter"></span>
        {#each days as day (day.getTime())}
          <span class="head" class:today={isToday(day)}>
            {day.toLocaleDateString(lang.current, { weekday: "short" })}
            <strong>{day.getDate()}</strong>
          </span>
        {/each}
      </div>
      <div class="row allday">
        <span class="gutter">{t("allDay")}</span>
        {#each days as day (day.getTime())}
          <span class="cell">
            {#each allDayOn(shown, day) as event (event.id)}
              <button class="chip" style:--color={colorOf(event)} onclick={() => edit(event)}>{event.title || t("untitled")}</button>
            {/each}
          </span>
        {/each}
      </div>
      <div class="scroll" bind:this={scroller}>
        <div class="row hours">
          <span class="gutter">
            {#each Array.from({ length: 23 }, (_, i) => i + 1) as hour (hour)}
              <span class="hour" style:top="{hour * HOUR}px">{hourLabel(hour)}</span>
            {/each}
          </span>
          {#each days as day (day.getTime())}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="column" onclick={(click) => pick(click, day)}>
              {#each layoutDay(shown, day) as placed (placed.event.id)}
                <button
                  class="event"
                  class:free={!placed.event.busy}
                  style:--color={colorOf(placed.event)}
                  style:top="{(placed.top / 60) * HOUR}px"
                  style:height="{(placed.height / 60) * HOUR - 2}px"
                  style:left="calc({placed.column} / {placed.columns} * 100%)"
                  style:width="calc(100% / {placed.columns} - 4px)"
                  onclick={() => edit(placed.event)}
                >
                  <strong>{placed.event.title || t("untitled")}</strong>
                  <span>{timeLabel(placed.event)}{placed.event.location ? ` · ${placed.event.location}` : ""}</span>
                </button>
              {/each}
              {#if isToday(day)}<span class="now" style:top="{nowTop}px" aria-label={t("now")}></span>{/if}
            </div>
          {/each}
        </div>
      </div>
    </div>
  </section>
</div>

{#if editing}
  <EventForm {stillpost} {calendars} event={editing.event} draft={editing.draft} onclose={closed} />
{/if}
{#if toast}<Toast>{toast}</Toast>{/if}

<style>
  .app {
    height: 100vh;
    display: flex;
  }
  aside {
    width: 200px;
    flex: none;
    padding: 16px 14px;
    border-right: 1px solid var(--line);
    background: var(--surface);
    overflow: auto;
  }
  h2 {
    margin: 0 0 10px;
    font-size: 12px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  h1 {
    flex: 1;
    margin: 0 0 0 8px;
    font-size: 17px;
    font-weight: 600;
  }
  .modes {
    display: flex;
    gap: 4px;
    margin-right: 8px;
  }
  .grid {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .row {
    display: grid;
    grid-template-columns: 56px repeat(var(--days), 1fr);
  }
  .gutter {
    color: var(--muted);
    font-size: 11px;
    text-align: right;
    padding-right: 8px;
  }
  .heads {
    border-bottom: 1px solid var(--line);
  }
  .head {
    padding: 6px 8px;
    color: var(--muted);
    display: flex;
    gap: 6px;
    align-items: baseline;
  }
  .head strong {
    color: var(--ink);
    font-size: 16px;
  }
  .head.today strong {
    color: var(--accent);
  }
  .allday {
    border-bottom: 1px solid var(--line);
    min-height: 28px;
  }
  .allday .gutter {
    padding-top: 6px;
  }
  .cell {
    border-left: 1px solid var(--line);
    padding: 3px;
    display: grid;
    gap: 2px;
    align-content: start;
  }
  .chip,
  .event {
    border: 0;
    border-left: 3px solid var(--color);
    border-radius: 6px;
    background: color-mix(in srgb, var(--color) 16%, var(--paper));
    color: var(--ink);
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .chip {
    padding: 2px 6px;
  }
  .scroll {
    flex: 1;
    overflow: auto;
  }
  .hours {
    height: calc(24 * var(--hour));
    position: relative;
  }
  .hours .gutter {
    position: relative;
  }
  .hour {
    position: absolute;
    right: 8px;
    translate: 0 -50%;
  }
  .column {
    position: relative;
    border-left: 1px solid var(--line);
    background: repeating-linear-gradient(
      to bottom,
      transparent 0,
      transparent calc(var(--hour) - 1px),
      var(--line) calc(var(--hour) - 1px),
      var(--line) var(--hour)
    );
  }
  .event {
    position: absolute;
    margin: 1px 2px;
    padding: 3px 6px;
    display: flex;
    flex-direction: column;
    gap: 1px;
    white-space: normal;
  }
  .event:focus-visible,
  .chip:focus-visible {
    outline: 2px solid var(--accent);
  }
  .event.free {
    background: var(--paper);
    border-left-style: dashed;
  }
  .event span {
    color: var(--muted);
  }
  .now {
    position: absolute;
    left: 0;
    right: 0;
    height: 2px;
    background: #d64545;
    pointer-events: none;
  }
  .now::before {
    content: "";
    position: absolute;
    left: -5px;
    top: -4px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: #d64545;
  }
  .muted {
    color: var(--muted);
  }
  .error {
    margin: 8px 16px 0;
    color: #c0392b;
  }
</style>
