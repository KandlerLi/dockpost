<script lang="ts">
  import { Button } from "@stillpost/components";
  import type { CalendarEvent, Stillpost, Task } from "@stillpost/sdk";
  import { onMount } from "svelte";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let events: CalendarEvent[] = $state([]);
  let tasks: Task[] = $state([]);
  let error: string | null = $state(null);

  const pad = (n: number) => String(n).padStart(2, "0");
  const isoDate = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  const time = (iso: string) => new Date(iso).toLocaleTimeString(stillpost.language, { timeStyle: "short" });

  async function load() {
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    const tomorrow = new Date(today);
    tomorrow.setDate(today.getDate() + 1);
    try {
      events = await stillpost.calendar.events({ from: today.toISOString(), to: tomorrow.toISOString() });
      tasks = (await stillpost.tasks.tasks()).filter((t) => t.due !== null && t.due <= isoDate(today));
      error = null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }

  onMount(() => {
    void load();
    const offCalendar = stillpost.on("calendar.synced", () => void load());
    const offTasks = stillpost.on("tasks.synced", () => void load());
    return () => {
      offCalendar();
      offTasks();
    };
  });
</script>

<main>
  <header>
    <h1>{new Date().toLocaleDateString(stillpost.language, { dateStyle: "full" })}</h1>
    <Button variant="quiet" onclick={load}>Refresh</Button>
  </header>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <h2>Events</h2>
  {#each events as event (event.account + event.id)}
    <p><span class="when">{event.allDay ? "All day" : `${time(event.start)}–${time(event.end)}`}</span> {event.title}</p>
  {:else}
    <p class="muted">Nothing planned.</p>
  {/each}

  <h2>Tasks due</h2>
  {#each tasks as task (task.account + task.id)}
    <p><span class="when">{task.important ? "★" : ""}</span> {task.title}</p>
  {:else}
    <p class="muted">Nothing due.</p>
  {/each}
</main>

<style>
  :global(body) {
    margin: 0;
    font: 14px/1.45 system-ui, sans-serif;
    color: var(--ink);
    background: var(--paper);
  }
  main {
    max-width: 640px;
    padding: 20px 24px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  h1 {
    margin: 0;
    font-size: 19px;
  }
  h2 {
    margin: 22px 0 6px;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--muted);
  }
  p {
    margin: 4px 0;
  }
  .when {
    display: inline-block;
    min-width: 110px;
    color: var(--muted);
  }
  .muted {
    color: var(--muted);
  }
  .error {
    color: #c0392b;
  }
</style>
