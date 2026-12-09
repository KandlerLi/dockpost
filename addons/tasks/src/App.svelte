<script lang="ts">
  import { Button, Toast } from "@stillpost/components";
  import { type EmailData, emailNote, type Command, type Stillpost, type Task, type TaskList } from "@stillpost/sdk";
  import { onMount } from "svelte";

  import { errorMessage, lang, t } from "./i18n.svelte";
  import { dueState, isoDate, type Selection, shown, targetList } from "./tasks";

  let { stillpost }: { stillpost: Stillpost } = $props();

  let lists: TaskList[] = $state([]);
  let tasks: Task[] = $state([]);
  let selection = $state<Selection>({ kind: "today" });
  let withDone = $state(false);
  let current: string | null = $state(null);
  /** A null task is a new one, going to `list`. */
  let editing: { task: Task | null; list?: TaskList; title: string; notes: string; due: string; important: boolean } | null = $state(null);
  let newTitle = $state("");
  let error: string | null = $state(null);
  let toast: string | null = $state(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  let input: HTMLInputElement | undefined = $state();
  let today = $state(isoDate(new Date()));

  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const visible = $derived(shown(tasks, selection, today, withDone && selection.kind === "list"));
  const heading = $derived(
    selection.kind === "today"
      ? t("today")
      : (lists.find((l) => selection.kind === "list" && l.account === selection.account && l.id === selection.id)?.name ?? ""),
  );
  const isSelected = (list: TaskList) => selection.kind === "list" && selection.account === list.account && selection.id === list.id;

  async function load() {
    try {
      lists = await stillpost.tasks.lists();
      tasks = await stillpost.tasks.tasks({ includeDone: withDone });
      error = null;
    } catch (e) {
      error = errorMessage(e);
    }
  }

  function notify(text: string) {
    toast = text;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), 4000);
  }

  /** Every change sends the whole task, as the core takes it. */
  async function save(task: Task, change: Partial<Pick<Task, "title" | "notes" | "due" | "done" | "important">>) {
    const next = { ...task, ...change };
    Object.assign(task, change);
    try {
      await stillpost.tasks.update({
        account: task.account,
        id: task.id,
        task: { title: next.title, notes: next.notes, due: next.due, done: next.done, important: next.important, timeZone },
      });
      if (change.done) notify(t("toast.done"));
    } catch (e) {
      error = errorMessage(e);
    }
    await load();
  }

  async function add(submit: SubmitEvent) {
    submit.preventDefault();
    const title = newTitle.trim();
    const list = targetList(selection, lists);
    if (!title || !list) return;
    newTitle = "";
    try {
      const due = selection.kind === "today" ? today : null;
      await stillpost.tasks.create({ account: list.account, task: { list: list.id, title, due, timeZone } });
    } catch (e) {
      error = errorMessage(e);
    }
    await load();
  }

  function edit(task: Task) {
    current = task.id;
    editing = { task, title: task.title, notes: task.notes, due: task.due ?? "", important: task.important };
  }

  async function saveEdit(submit: SubmitEvent) {
    submit.preventDefault();
    if (!editing) return;
    const { task, list, title, notes, due, important } = editing;
    editing = null;
    if (task) return save(task, { title: title.trim(), notes, due: due || null, important });
    if (!list) return;
    try {
      await stillpost.tasks.create({
        account: list.account,
        task: { list: list.id, title: title.trim(), notes, due: due || null, important, timeZone },
      });
    } catch (e) {
      error = errorMessage(e);
    }
    await load();
  }

  /** Another view's email becomes a new task here, saved only once the user confirms it. */
  async function fromEmail(email: EmailData) {
    if (!lists.length) await load();
    const list = targetList(selection, lists);
    if (!list) {
      error = t("noLists");
      return;
    }
    editing = { task: null, list, title: email.subject, notes: emailNote(email), due: "", important: false };
  }

  async function remove() {
    if (!editing) return;
    const { task } = editing;
    editing = null;
    if (!task) return;
    try {
      await stillpost.tasks.remove({ account: task.account, id: task.id });
      notify(t("toast.removed"));
    } catch (e) {
      error = errorMessage(e);
    }
    await load();
  }

  async function toggleDone() {
    await stillpost.storage.set("withDone", withDone).catch(() => {});
    await load();
  }

  function step(by: 1 | -1) {
    const index = visible.findIndex((task) => task.id === current);
    const next = visible[index === -1 ? 0 : index + by];
    if (next) {
      current = next.id;
      document.getElementById(`t-${next.id}`)?.scrollIntoView({ block: "nearest" });
    }
  }

  const selected = () => visible.find((task) => task.id === current);

  const actions: Record<string, { key: string; run: () => unknown }> = {
    new: { key: "N", run: () => input?.focus() },
    today: { key: "T", run: () => (selection = { kind: "today" }) },
    next: { key: "J", run: () => step(1) },
    previous: { key: "K", run: () => step(-1) },
    complete: {
      key: "X",
      run: () => {
        const task = selected();
        if (task) void save(task, { done: !task.done });
      },
    },
    edit: {
      key: "E",
      run: () => {
        const task = selected();
        if (task) edit(task);
      },
    },
  };
  const keys: Record<string, string> = { ArrowDown: "next", ArrowUp: "previous", Enter: "edit" };
  for (const [id, action] of Object.entries(actions)) keys[action.key.toLowerCase()] = id;

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      editing = null;
      input?.blur();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || editing) return;
    const target = event.target as HTMLElement;
    if (["INPUT", "TEXTAREA", "BUTTON"].includes(target.tagName)) return;
    const id = keys[event.key];
    if (!id) return;
    event.preventDefault();
    void actions[id]?.run();
  }

  onMount(() => {
    stillpost.storage
      .get<boolean>("withDone")
      .then((stored) => (withDone = stored ?? false))
      .catch(() => {})
      .finally(() => void load());
    const registerCommands = () => {
      const commands: Command[] = Object.entries(actions).map(([id, a]) => ({ id, title: t(`command.${id}`), shortcut: a.key }));
      stillpost.shell.commands(commands).catch((e) => (error = errorMessage(e)));
    };
    registerCommands();
    const offLanguage = stillpost.on("language", registerCommands);
    const offSync = stillpost.on("tasks.synced", () => void load());
    const offCommand = stillpost.on("command", ({ id }) => void actions[id]?.run());
    const offAction = stillpost.on("action", ({ id, data }) => {
      if (id === "create-task") void fromEmail(data as EmailData);
    });
    const clock = setInterval(() => (today = isoDate(new Date())), 60_000);
    return () => {
      offAction();
      offLanguage();
      offSync();
      offCommand();
      clearInterval(clock);
    };
  });

  const dayLabel = (day: string) =>
    new Date(`${day}T12:00`).toLocaleDateString(lang.current, { weekday: "short", day: "numeric", month: "short" });
  const dueLabel = (task: Task) => {
    const state = dueState(task, today);
    if (!task.due || !state) return "";
    if (state === "overdue") return t("due.overdue", { date: dayLabel(task.due) });
    if (state === "today") return t("due.today");
    return dayLabel(task.due);
  };
</script>

<svelte:window {onkeydown} />

<div class="app">
  <aside aria-label={t("lists")}>
    <button class="entry" class:active={selection.kind === "today"} onclick={() => (selection = { kind: "today" })}>
      {t("today")}
      <span class="count">{shown(tasks, { kind: "today" }, today, false).length || ""}</span>
    </button>
    <h2>{t("lists")}</h2>
    {#if lists.length === 0}<p class="muted">{t("noLists")}</p>{/if}
    {#each lists as list (list.account + "\n" + list.id)}
      <button class="entry" class:active={isSelected(list)} onclick={() => (selection = { kind: "list", account: list.account, id: list.id })}>
        <span class="name">{list.name}</span>
        <span class="count">{shown(tasks, { kind: "list", account: list.account, id: list.id }, today, false).length || ""}</span>
      </button>
    {/each}
  </aside>

  <section class="main">
    <header>
      <h1>{heading}</h1>
      {#if selection.kind === "list"}
        <label class="check"><input type="checkbox" bind:checked={withDone} onchange={toggleDone} /> {t("showDone")}</label>
      {/if}
    </header>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <form class="add" onsubmit={add}>
      <input
        bind:this={input}
        bind:value={newTitle}
        placeholder="{selection.kind === 'today' ? t('add.today') : t('add')} (N)"
        aria-label={t("add")}
        disabled={lists.length === 0}
      />
    </form>
    {#if visible.length === 0 && lists.length}<p class="muted pad">{t(selection.kind === "today" ? "empty.today" : "empty")}</p>{/if}
    <ul>
      {#each visible as task (task.account + "\n" + task.id)}
        <li id="t-{task.id}" class:current={current === task.id} class:done={task.done}>
          <input
            type="checkbox"
            checked={task.done}
            onchange={() => save(task, { done: !task.done })}
            aria-label={t(task.done ? "reopen" : "complete", { title: task.title || t("untitled") })}
          />
          <button class="title" onclick={() => edit(task)}>
            <span>{task.title || t("untitled")}</span>
            {#if task.notes}<span class="notes">{task.notes}</span>{/if}
          </button>
          {#if task.due}<span class="due {dueState(task, today)}">{dueLabel(task)}</span>{/if}
          <button
            class="star"
            class:on={task.important}
            aria-pressed={task.important}
            aria-label={t("important")}
            title={t("important")}
            onclick={() => save(task, { important: !task.important })}>★</button
          >
        </li>
      {/each}
    </ul>
  </section>

  {#if editing}
    <form class="edit" onsubmit={saveEdit} aria-label={editing.task?.title ?? t("form.new")}>
      <input class="big" bind:value={editing.title} aria-label={t("form.title")} placeholder={t("form.title")} />
      <label><span>{t("form.due")}</span><input type="date" bind:value={editing.due} /></label>
      <label class="check"><input type="checkbox" bind:checked={editing.important} /> {t("form.important")}</label>
      <label class="stack"><span>{t("form.notes")}</span><textarea rows="6" bind:value={editing.notes}></textarea></label>
      <footer>
        {#if editing.task}<Button type="button" variant="quiet" onclick={remove}>{t("form.remove")}</Button>{/if}
        <span class="spacer"></span>
        <Button type="button" onclick={() => (editing = null)}>{t("form.cancel")}</Button>
        <Button type="submit" variant="primary">{t("form.save")}</Button>
      </footer>
    </form>
  {/if}
</div>

{#if toast}<Toast>{toast}</Toast>{/if}

<style>
  .app {
    height: 100vh;
    display: flex;
  }
  aside {
    width: 220px;
    flex: none;
    padding: 14px 10px;
    border-right: 1px solid var(--line);
    background: var(--surface);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  h2 {
    margin: 16px 8px 6px;
    font-size: 12px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--muted);
  }
  .entry {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--ink);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .entry:hover {
    background: var(--hover);
  }
  .entry.active {
    background: var(--accent);
    color: var(--accent-ink);
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    margin-left: auto;
    font-size: 12px;
    opacity: 0.7;
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px 20px 6px;
  }
  h1 {
    flex: 1;
    margin: 0;
    font-size: 19px;
    font-weight: 600;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .add {
    padding: 6px 20px 10px;
  }
  input,
  textarea {
    font: inherit;
    color: var(--ink);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 7px 10px;
  }
  .add input {
    width: 100%;
    box-sizing: border-box;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    width: 16px;
    height: 16px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0 12px 20px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    border-radius: 8px;
    border-bottom: 1px solid var(--line);
  }
  li.current {
    background: var(--hover);
  }
  li.done .title span:first-child {
    text-decoration: line-through;
    color: var(--muted);
  }
  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    border: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    text-align: left;
    cursor: pointer;
    padding: 2px 0;
  }
  .notes {
    color: var(--muted);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .due {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  .due.today {
    color: var(--accent);
    font-weight: 600;
  }
  .due.overdue {
    color: #c0392b;
  }
  .star {
    border: 0;
    background: transparent;
    color: var(--line);
    font-size: 16px;
    cursor: pointer;
  }
  .star.on {
    color: #d9822b;
  }
  .edit {
    width: 320px;
    flex: none;
    border-left: 1px solid var(--line);
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    background: var(--paper);
  }
  .edit label:not(.check) {
    display: grid;
    grid-template-columns: 60px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--muted);
  }
  .edit label.stack {
    grid-template-columns: 1fr;
  }
  .big {
    font-size: 16px;
    font-weight: 600;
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
  }
  .pad {
    padding: 0 20px;
  }
  .error {
    margin: 4px 20px;
    color: #c0392b;
  }
</style>
