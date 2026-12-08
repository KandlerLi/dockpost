# 2. Svelte for the shell and the default add-ons

- Status: accepted
- Date: 2026-12-08

## Context

The Tauri shell and the default add-ons (Mail Classic, calendar, tasks) need a
web UI framework. The interface is meant to be calm and lightweight, and
add-on UIs run in their own sandboxed iframes.

Options considered: Svelte, React.

## Decision

The shell and the default add-ons use Svelte with TypeScript, built with Vite.

## Consequences

- Small bundles and little runtime overhead, which matches the lightweight
  goal.
- The SDK's component library (list, button, input, panel, dialog, toast,
  segmented control) is written in Svelte first.
- Third-party add-ons are not bound to Svelte: each add-on UI is a web bundle
  in its own iframe and talks to the core only through the SDK's typed RPC.
- React would offer a larger ecosystem and contributor pool at the cost of
  heavier bundles.
