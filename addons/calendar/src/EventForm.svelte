<script lang="ts">
  import { Button } from "@stillpost/components";
  import type { Calendar, CalendarEvent, Scope, Stillpost } from "@stillpost/sdk";
  import { onMount } from "svelte";

  import { errorMessage, t } from "./i18n.svelte";
  import { calendarKey, detailsOf, type Draft } from "./time";

  let {
    stillpost,
    calendars,
    event,
    draft: initial,
    onclose,
  }: {
    stillpost: Stillpost;
    calendars: Calendar[];
    /** The event being edited; null for a new one. */
    event: CalendarEvent | null;
    draft: Draft;
    onclose: (done?: "saved" | "removed") => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let draft: Draft = $state({ ...initial });
  let scope: Scope = $state("occurrence");
  let error: string | null = $state(null);
  let busy = $state(false);
  let titleInput: HTMLInputElement | undefined = $state();

  const writable = $derived(calendars.filter((c) => !c.readOnly));
  const readOnly = $derived(
    event !== null && calendars.find((c) => calendarKey(c.account, c.id) === draft.calendar)?.readOnly !== false,
  );
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;

  async function save(submit: SubmitEvent) {
    submit.preventDefault();
    const result = detailsOf(draft, timeZone);
    if ("invalid" in result) {
      error = t(result.invalid);
      return;
    }
    busy = true;
    try {
      if (event) {
        await stillpost.calendar.update({ account: event.account, id: event.id, event: result.event, scope: event.series ? scope : "series" });
      } else {
        await stillpost.calendar.create(result);
      }
      onclose("saved");
    } catch (e) {
      error = errorMessage(e);
      busy = false;
    }
  }

  async function remove() {
    if (!event) return;
    busy = true;
    try {
      await stillpost.calendar.remove({ account: event.account, id: event.id, scope: event.series ? scope : "series" });
      onclose("removed");
    } catch (e) {
      error = errorMessage(e);
      busy = false;
    }
  }

  function onkeydown(key: KeyboardEvent) {
    if (key.key === "Escape") onclose();
  }

  onMount(() => titleInput?.focus());
</script>

<svelte:window {onkeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events (Escape closes it, on the window) -->
<div class="backdrop" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <form aria-label={t(event ? "form.edit" : "form.new")} onsubmit={save}>
    <input class="title" bind:this={titleInput} bind:value={draft.title} placeholder={t("form.title")} aria-label={t("form.title")} disabled={readOnly} />

    <label>
      <span>{t("form.calendar")}</span>
      <select bind:value={draft.calendar} disabled={readOnly || event !== null}>
        {#each event ? calendars : writable as calendar (calendarKey(calendar.account, calendar.id))}
          <option value={calendarKey(calendar.account, calendar.id)}>{calendar.name}</option>
        {/each}
      </select>
    </label>

    <label class="check">
      <input type="checkbox" bind:checked={draft.allDay} disabled={readOnly} />
      <span>{t("form.allDay")}</span>
    </label>

    <label>
      <span>{t("form.starts")}</span>
      <span class="when">
        <input type="date" bind:value={draft.date} required disabled={readOnly} />
        {#if !draft.allDay}<input type="time" bind:value={draft.start} required disabled={readOnly} />{/if}
      </span>
    </label>
    <label>
      <span>{t("form.ends")}</span>
      <span class="when">
        <input type="date" bind:value={draft.endDate} required disabled={readOnly} />
        {#if !draft.allDay}<input type="time" bind:value={draft.end} required disabled={readOnly} />{/if}
      </span>
    </label>

    {#if !event}
      <label>
        <span>{t("form.repeat")}</span>
        <select bind:value={draft.repeat}>
          {#each ["", "daily", "weekly", "monthly", "yearly"] as repeat (repeat)}
            <option value={repeat}>{t(`repeat.${repeat || "none"}`)}</option>
          {/each}
        </select>
      </label>
    {/if}

    <label>
      <span>{t("form.location")}</span>
      <input bind:value={draft.location} disabled={readOnly} />
    </label>
    <label>
      <span>{t("form.description")}</span>
      <textarea rows="3" bind:value={draft.description} disabled={readOnly}></textarea>
    </label>

    {#if event?.series && !readOnly}
      <fieldset>
        <legend>{t("form.scope")}</legend>
        <label class="check"><input type="radio" bind:group={scope} value="occurrence" /> <span>{t("scope.occurrence")}</span></label>
        <label class="check"><input type="radio" bind:group={scope} value="series" /> <span>{t("scope.series")}</span></label>
      </fieldset>
    {/if}

    {#if readOnly}<p class="muted">{t("form.readOnly")}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <footer>
      {#if event && !readOnly}<Button type="button" variant="quiet" onclick={remove} disabled={busy}>{t("form.remove")}</Button>{/if}
      <span class="spacer"></span>
      <Button type="button" onclick={() => onclose()}>{t("form.cancel")}</Button>
      {#if !readOnly}<Button type="submit" variant="primary" disabled={busy}>{t("form.save")}</Button>{/if}
    </footer>
  </form>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--ink) 25%, transparent);
    z-index: 10;
  }
  form {
    width: min(440px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow: auto;
    display: grid;
    gap: 12px;
    padding: 20px;
    border-radius: var(--radius);
    background: var(--paper);
    box-shadow: var(--shadow);
  }
  label {
    display: grid;
    grid-template-columns: 90px 1fr;
    align-items: center;
    gap: 10px;
  }
  label > span:first-child {
    color: var(--muted);
  }
  .check {
    display: flex;
    gap: 8px;
  }
  .check > span:first-child,
  .check span {
    color: var(--ink);
  }
  .when {
    display: flex;
    gap: 6px;
  }
  input,
  select,
  textarea {
    font: inherit;
    color: var(--ink);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 5px 8px;
    min-width: 0;
  }
  .when input {
    flex: 1;
  }
  input[type="checkbox"],
  input[type="radio"] {
    accent-color: var(--accent);
  }
  .title {
    font-size: 17px;
    font-weight: 600;
    border: 0;
    background: transparent;
    padding: 2px 0;
  }
  .title:focus {
    outline: none;
    border-bottom: 2px solid var(--accent);
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 6px;
  }
  legend {
    color: var(--muted);
    padding: 0 0 6px;
  }
  footer {
    display: flex;
    gap: 8px;
  }
  .spacer {
    flex: 1;
  }
  .muted {
    color: var(--muted);
    margin: 0;
  }
  .error {
    color: #c0392b;
    margin: 0;
  }
</style>
