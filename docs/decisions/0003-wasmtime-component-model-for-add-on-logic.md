# 3. wasmtime and the Component Model for add-on logic

- Status: accepted
- Date: 2026-12-08

## Context

Add-on logic (providers, background jobs) must run identically on Windows,
macOS and Linux and in a sandbox with no ambient access to the filesystem or
the network. Contracts such as `mail.store` need a language-neutral interface
definition.

Options considered: wasmtime with the WebAssembly Component Model, Extism.

## Decision

Add-on logic runs as WebAssembly components in wasmtime. Contracts are defined
as WIT interfaces.

## Consequences

- Contracts are written in a standard IDL (WIT), and add-ons can be built in
  any language with Component Model tooling (Rust, Go, JavaScript, Python, …).
- The core grants capabilities explicitly; a component has no filesystem or
  socket access unless the host provides it. Network access goes through the
  core and is limited to the hosts in the add-on's manifest.
- The Component Model tooling is younger than Extism's plugin API, so the
  host side takes more work up front.
