<script lang="ts">
  import { PROTOCOL, type ConnectMessage, isReady } from "@stillpost/sdk/protocol";

  import { type AddonView, checkedInvocation, type CoreCall, offeredActions, serve, tokens, viewCommands } from "./addons";
  import { addonCall, measureLog, onSyncEvents } from "./core";
  import { t, viewLanguage, wanted } from "./i18n.svelte";
  import { connected, deliver, registerCommand, shell, unregisterCommands } from "./shell.svelte";

  let { view }: { view: AddonView } = $props();

  let frame: HTMLIFrameElement | undefined = $state();
  let stopped = $state(false);
  let disconnect: (() => void) | undefined;
  let sendLanguage: ((language: string) => void) | undefined = $state();
  let sentLanguage = "";
  const measure = import.meta.env.VITE_MEASURE ? measureLog : undefined;
  const created = performance.now();
  let loaded = 0;

  $effect(() => {
    const language = viewLanguage(view.languages);
    if (sendLanguage && language !== sentLanguage) sendLanguage(language);
  });

  /**
   * Connects the view when it announces itself. A second announcement means a new page
   * in the frame: the view left its page, so it is stopped, not reconnected.
   */
  function onmessage(event: MessageEvent) {
    if (!frame?.contentWindow || event.source !== frame.contentWindow || !isReady(event.data)) return;
    if (disconnect) {
      stop();
      return;
    }
    measure?.(`connect ${view.id} load=${(loaded - created).toFixed(1)} ready=${(performance.now() - created).toFixed(1)}`);
    const { port1, port2 } = new MessageChannel();
    sentLanguage = viewLanguage(view.languages);
    const connect: ConnectMessage = { type: "stillpost:connect", protocol: PROTOCOL, language: sentLanguage };
    // The sandboxed view has an opaque origin, so "*" is the only target that reaches it.
    frame.contentWindow.postMessage(connect, "*", [port2]);
    const prefix = `${view.id}:`;
    // Calls to the shell itself are answered here; everything else goes to the core.
    const call: CoreCall = async (addon, method, params) => {
      if (method === "shell.palette") {
        shell.paletteOpen = true;
        return null;
      }
      if (method === "shell.commands") {
        const commands = viewCommands(params);
        unregisterCommands(prefix);
        for (const { id, title, shortcut } of commands) {
          const run = () => {
            shell.active = view.id;
            send({ kind: "event", name: "command", data: { id } });
          };
          registerCommand({ id: prefix + id, title, shortcut, run });
        }
        return null;
      }
      if (method === "actions.list") {
        return offeredActions(shell.views, (params as { kind?: unknown } | null)?.kind, wanted(), view.id);
      }
      // The target is shown with the data, and saves only what the user confirms there.
      if (method === "actions.invoke") {
        const { addon: target, id, data } = checkedInvocation(shell.views, params);
        shell.active = target;
        deliver(target, { kind: "event", name: "action", data: { id, data } });
        return null;
      }
      return addonCall(addon, method, params);
    };
    const send = serve(port1, view.id, call, measure);
    const offDelivery = connected(view.id, send);
    sendLanguage = (language) => {
      sentLanguage = language;
      send({ kind: "event", name: "language", data: { language } });
    };

    const root = document.documentElement;
    const sendTokens = () => send(tokens(getComputedStyle(root)));
    sendTokens();
    const theme = new MutationObserver(sendTokens);
    theme.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    const scheme = matchMedia("(prefers-color-scheme: dark)");
    scheme.addEventListener("change", sendTokens);
    // ponytail: every sync is announced to every kind of view; split once reports say which changed.
    const synced = ["mail", "calendar", "tasks"].filter((kind) => view.permissions.includes(`${kind}:read`));
    const unsubscribe = synced.length
      ? onSyncEvents((data) => synced.forEach((kind) => send({ kind: "event", name: `${kind}.synced`, data })))
      : () => {};

    disconnect = () => {
      theme.disconnect();
      scheme.removeEventListener("change", sendTokens);
      unsubscribe();
      unregisterCommands(prefix);
      offDelivery();
      sendLanguage = undefined;
      port1.close();
    };
  }

  function stop() {
    disconnect?.();
    stopped = true;
  }

  $effect(() => () => disconnect?.());
</script>

<svelte:window {onmessage} />

{#if stopped}
  <p class="stopped" role="alert">{t("frame.stopped", { title: view.title })}</p>
{:else}
  <iframe
    bind:this={frame}
    src={view.url}
    title={view.title}
    sandbox="allow-scripts"
    referrerpolicy="no-referrer"
    onload={() => (loaded ||= performance.now())}
  ></iframe>
{/if}

<style>
  iframe {
    width: 100%;
    height: 100%;
    border: 0;
    display: block;
  }
  .stopped {
    margin: auto;
    color: var(--muted);
  }
</style>
