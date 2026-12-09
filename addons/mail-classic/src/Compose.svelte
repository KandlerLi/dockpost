<script lang="ts">
  import { Button } from "@stillpost/components";
  import type { OutgoingMessage, Stillpost } from "@stillpost/sdk";

  import { formatRecipients, parseRecipients } from "./addresses";
  import { t } from "./i18n.svelte";

  let {
    stillpost,
    account,
    draft = $bindable(),
    message,
    onclose,
  }: {
    stillpost: Stillpost;
    account: string;
    draft?: string;
    message: OutgoingMessage;
    onclose: (result: { sent?: boolean; queued?: boolean; discarded?: boolean }) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let to = $state(formatRecipients(message.to));
  // svelte-ignore state_referenced_locally
  let cc = $state(formatRecipients(message.cc));
  // svelte-ignore state_referenced_locally
  let showCc = $state(Boolean(message.cc?.length));
  // svelte-ignore state_referenced_locally
  let subject = $state(message.subject);
  // svelte-ignore state_referenced_locally
  let text = $state(message.text);
  let status = $state("");
  let error: string | null = $state(null);
  let busy = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const describe = (e: unknown) => (e instanceof Error ? e.message : String(e));

  function current(): { message: OutgoingMessage; invalid: string[] } {
    const toList = parseRecipients(to);
    const ccList = parseRecipients(cc);
    return {
      message: {
        to: toList.recipients,
        cc: ccList.recipients,
        subject,
        text,
        replyToEmail: message.replyToEmail ?? null,
      },
      invalid: [...toList.invalid, ...ccList.invalid],
    };
  }

  async function save() {
    clearTimeout(timer);
    const saved = await stillpost.mail.saveDraft({ account, draft, message: current().message });
    draft = saved.id;
    status = t("compose.saved");
  }

  function changed() {
    status = "";
    clearTimeout(timer);
    timer = setTimeout(() => save().catch((e) => (error = describe(e))), 1500);
  }

  async function send() {
    const { message: next, invalid } = current();
    if (invalid.length) {
      error = t("compose.invalid", { addresses: invalid.join(", ") });
      return;
    }
    if (!next.to.length && !next.cc?.length) {
      error = t("compose.noRecipient");
      return;
    }
    busy = true;
    try {
      await save();
      const { queued } = await stillpost.mail.send({ account, draft: draft! });
      onclose({ sent: true, queued });
    } catch (e) {
      error = describe(e);
    } finally {
      busy = false;
    }
  }

  async function close() {
    try {
      await save();
      onclose({});
    } catch (e) {
      error = describe(e);
    }
  }

  async function discard() {
    clearTimeout(timer);
    try {
      if (draft) await stillpost.mail.discardDraft({ account, draft });
      onclose({ discarded: true });
    } catch (e) {
      error = describe(e);
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
      event.preventDefault();
      void send();
    } else if (event.key === "Escape") {
      event.preventDefault();
      void close();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="compose" aria-label={t("compose")} onsubmit={(e) => (e.preventDefault(), send())} {onkeydown}>
  <label>
    <span>{t("compose.to")}</span>
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value={to} oninput={changed} autofocus={!to} autocomplete="off" />
    {#if !showCc}<button type="button" class="link" onclick={() => (showCc = true)}>{t("compose.cc")}</button>{/if}
  </label>
  {#if showCc}
    <label><span>{t("compose.cc")}</span><input bind:value={cc} oninput={changed} autocomplete="off" /></label>
  {/if}
  <label><span>{t("compose.subject")}</span><input bind:value={subject} oninput={changed} /></label>
  <!-- svelte-ignore a11y_autofocus -->
  <textarea bind:value={text} oninput={changed} aria-label={t("compose.message")} autofocus={Boolean(to)}></textarea>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <footer>
    <Button variant="primary" type="submit" disabled={busy}>{t("compose.send")}</Button>
    <span class="muted">{t("compose.hint")}</span>
    <span class="status muted" role="status">{status}</span>
    <Button variant="quiet" type="button" onclick={close}>{t("compose.close")}</Button>
    <Button variant="quiet" type="button" onclick={discard}>{t("compose.discard")}</Button>
  </footer>
</form>

<style>
  .compose {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  label {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 20px;
    border-bottom: 1px solid var(--line);
  }
  label span {
    width: 56px;
    color: var(--muted);
  }
  input,
  textarea {
    flex: 1;
    border: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    outline: none;
  }
  textarea {
    padding: 14px 20px;
    resize: none;
    line-height: 1.5;
  }
  .link {
    border: 0;
    background: none;
    color: var(--muted);
    font: inherit;
    cursor: pointer;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 20px;
    border-top: 1px solid var(--line);
  }
  .status {
    flex: 1;
  }
  .muted {
    color: var(--muted);
    font-size: 12px;
  }
  .error {
    margin: 0;
    padding: 6px 20px;
    color: #c2362f;
  }
</style>
