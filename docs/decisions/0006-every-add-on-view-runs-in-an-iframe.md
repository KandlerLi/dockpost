# 6. Every add-on view runs in an iframe

- Status: accepted
- Date: 2026-12-10

## Context

Every add-on view, the built-in ones included, runs in a sandboxed iframe with
an opaque origin and a CSP of its own, and reaches the core through the SDK
over a MessagePort ([architecture](../architecture.md), "How views are isolated").
The open question was whether trusted first-party views should instead render
in the shell's own DOM for speed, before the SDK is frozen at 1.0.

Rendering in the shell's DOM would give up, for those views:

- the per-add-on CSP (no network, only the add-on's own files);
- the opaque origin, which keeps a view away from the shell's storage and from
  Tauri's IPC, injected into the shell's frame only;
- one isolation model for every add-on, and with it the proof that the
  built-in views need nothing beyond the public SDK.

So the question is what the iframe costs.

## Measurements

Measured on 2026-12-10 in a development build on Linux (WebKitGTK 4.1), with a
real mail account, built with `VITE_MEASURE=1`. In such builds the shell logs
each view's start and, per call, the time spent in the shell and the core, the
result's size and the view's whole round trip. The difference, `ports`, is the
MessagePort hop both ways, with copying the result and any wait for the view's
event loop. Timers have a resolution of 1 ms.

| What | Median | Notes |
| --- | --- | --- |
| Iframe created → page loaded | 49–52 ms | three views loading at once |
| Page loaded → SDK connected | 3–5 ms | |
| Shell-only call (`actions.list`), idle, 91 calls | 1 ms round trip | p90 1 ms: the hop is below the timer's resolution |
| `mail.emails`, 64 KB result | 16 ms round trip | 13.5 ms shell and core, 2.5 ms ports |
| `mail.message` | 180 ms round trip | 170 ms rendering in the core, 6 ms ports |
| `mail.update` | 113.5 ms round trip | 106.5 ms core and server, 6.5 ms ports |
| Calls during start-up | up to 230 ms ports | the views' event loops are busy mounting; the hop itself is not slower |

Memory: the web process holding the shell and all views uses 240–300 MB.
Adding or removing a view changed it by less than the variation between two
runs (about 25 MB), so a view's own cost is below what `ps` can tell apart.

Not measured: macOS (WKWebView) and Windows (WebView2), which may run frames
differently, such as in processes of their own.

## Decision

Every add-on view keeps running in a sandboxed iframe. Built-in views get no
faster path into the shell's DOM.

The hop costs about a millisecond and a few more for large results, against
the tens to hundreds of milliseconds the core and the servers take for the same
calls. The slow moments users would notice, rendering a message and syncing,
happen in the core either way. Start-up delays come from views mounting at the
same time, which they would also do in the shell's DOM.

## Consequences

- The SDK frozen at 1.0 has one transport, the MessagePort; no second API for
  trusted views.
- Built-in views keep proving that the public SDK is enough.
- Large results are copied once more than they would be in the shell. If that
  starts to matter, `mail.emails` can page smaller or send transferable
  buffers, without changing the isolation model.
- Start-up can be smoothed by mounting views other than the visible one
  later, when they are first shown.
- Revisit if a measurement on macOS or Windows shows a view costing more than
  about 20 MB, or a hop above one frame (16 ms) while idle; the
  `VITE_MEASURE=1` build reproduces this table.
