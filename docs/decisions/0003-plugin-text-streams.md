# 0003. Real-time plugin writes through text streams

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
AI plugins should be able to write generated text into a buffer as it
arrives. Rue plans several agents working at the same time (each in its own
sandbox and worktree), so concurrent writers must not break each other or
the user's typing.

## Decision
Three `editor-write` methods: `editor/stream/open { buffer, at }` →
`{ stream }`, `editor/stream/write { stream, text }` and
`editor/stream/close { stream, cancel? }`. Ruvi tracks the stream's range
with an extmark, queues writes and applies them at most once per screen
update (one insertion per stream), and joins all writes of a stream into one
undo step. Streams end when their buffer closes or their plugin stops; a
plugin may only touch its own streams and has at most 16 open.

## Rationale
The host owns the position, so a write needs no buffer version and never
fails because the user or another agent edited elsewhere. Per-frame batching
follows decision 0001. One undo step per answer matches what a user expects
from "undo what the AI wrote". `cancel` gives a clean abort.

## Alternatives rejected
- Plain `editor/edit` per chunk: each chunk is its own undo step, and each
  one fails with a stale version as soon as anyone else edits the buffer.
- An optional `stream` tag on `editor/edit`: one undo step, but every chunk
  still carries a version and positions, so concurrent edits make it fail
  and the plugin must re-read and retry.
