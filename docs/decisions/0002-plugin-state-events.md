# 0002. Plugin state events, at most one per screen update

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
The plugin protocol (`:help plugin-api`) only sent life cycle events
(`BufReadPost`, `BufWritePost`, `InsertEnter`, ...). An AI plugin needs to
know when the user types, moves the cursor or changes mode, to keep its
context fresh, without polling `editor/text`.

## Decision
Add three subscribable events: `TextChanged` `{ buffer, version }`,
`CursorMoved` `{ buffer, cursor }` and `ModeChanged` `{ mode }`. Ruvi
compares a small snapshot of the editor (active buffer, its version, the
cursor, the mode) once per screen update and sends at most one of each event
per update. Events carry no text; a plugin reads what it needs with
`editor/text` and `lines`.

## Rationale
One event per update follows the per-frame rule of 0001: typing fast never
floods a plugin, and the work is a few integer comparisons when nobody
subscribed. Sending no text keeps messages tiny and leaves the plugin to ask
only for the range it needs.

## Alternatives rejected
- No state events: AI plugins would have to poll the buffer, which costs
  more and lags behind the user.
- One event per change (like Neovim's `on_bytes`): exact, but one message
  per keystroke and the text in every message, against the per-frame rule.
