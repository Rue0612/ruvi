# 0001. Plugin wire format: JSON-RPC only

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
PR 68 made the external plugin protocol JSON-RPC 2.0 over stdio with LSP
`Content-Length` framing, replacing the MessagePack plan in `ARCHITECTURE.md`
without asking Rue. Rue reopened it because AI plugins (opencode, Antigravity)
will stream a lot of text, edits and files into the editor.

A benchmark (scratch branch `claude/project-thread-k9ggxj`,
`scratch/wire-bench/`, `serde_json` vs `rmp-serde`, same structs and framing,
release build) measured:

| Workload | JSON | MessagePack |
| :--- | ---: | ---: |
| 100k token messages through an OS pipe | 0.55 µs/msg | 0.42 µs/msg |
| Token round trip (chunk + ack), median | 25 µs | 24 µs |
| 200 edits (13 KB), encode + decode | 115 µs | 52 µs |
| 1 MB source file, encode + decode | 2.5 ms | 0.12 ms |
| 5 MB escape-heavy text, encode + decode | 23.5 ms | 1.0 ms |

## Decision
Plugins speak JSON-RPC 2.0 only, framed with `Content-Length` like LSP. No
MessagePack and no negotiated second encoding. Performance comes from the
shape of the protocol instead of the encoding:

1. Encode and decode on the plugin I/O thread, never on the render thread.
2. Send ranges, not whole buffers: `editor/text` takes `lines`, `editor/edit`
   takes ranged edits. Plugins with `project-read` read files from disk.
3. Streamed text is coalesced: Ruvi applies plugin updates at most once per
   frame, and plugins are asked to batch generated text per frame (~16 ms).
4. Typed `serde` structs on hot paths (no `serde_json::Value`), reused
   buffers, and header plus body written in one call.
5. `plugins.max_message_len` (8 MiB) bounds every message.

## Rationale
- Token streaming, the main AI workload, costs the same in both encodings: an
  LLM emits 50 to 200 tokens per second, about 0.01% of one core in JSON, and
  pipe latency dominates the round trip.
- MessagePack only wins on multi-megabyte payloads, which rule 2 avoids.
- The AI ecosystem Ruvi integrates with is JSON-RPC: MCP, ACP (`opencode acp`,
  Gemini CLI, Claude Code adapters) and LSP. Plugins bridging to them need no
  re-encoding.
- JSON is in the standard library of Python, JavaScript and Go, works from
  shell scripts, and keeps protocol logs readable.
- No new dependency; the LSP codec is reused.

## Alternatives rejected
- MessagePack only (Neovim's choice): every plugin needs a msgpack library,
  logs become unreadable, and it diverges from MCP/ACP/LSP for gains that do
  not show in streaming.
- JSON plus MessagePack negotiated in `initialize`: fastest for large
  payloads, but a second codec, a new crate (`rmp-serde`) and twice the test
  surface for a case the range-based API already avoids.
- Newline-delimited JSON (MCP and ACP stdio): `Content-Length` lets the
  reader allocate once without scanning for newlines and reuses the LSP codec.
