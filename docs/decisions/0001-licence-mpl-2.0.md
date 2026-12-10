# 1. Licence: MPL-2.0

- Status: accepted
- Date: 2026-12-08

## Context

Dockpost is open source and is meant to grow an ecosystem of third-party
add-ons. The licence has to keep improvements to Dockpost itself open while
letting add-on authors choose their own licence.

Options considered: MPL-2.0, Apache-2.0, AGPL-3.0.

## Decision

Dockpost is licensed under the Mozilla Public License 2.0.

## Consequences

- Changes to Dockpost's own files stay open source (file-level copyleft).
- Add-ons talk to Dockpost only through its contracts and may use any
  licence, including proprietary ones.
- Dependencies must carry a licence compatible with MPL-2.0; `deny.toml`
  enforces an allow list in CI.
- Apache-2.0 would also allow closed forks of the core; AGPL-3.0 would make
  the licence status of add-ons unclear.
