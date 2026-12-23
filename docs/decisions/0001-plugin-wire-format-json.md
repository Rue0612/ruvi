# 0001. Plugin wire format: JSON-RPC only

Accepted, 2026-12-12

**Decision:** plugins speak JSON-RPC 2.0 over stdio, framed with `Content-Length` like LSP. Speed comes from sending little:
- Encode and decode off the render thread.
- Send line ranges and ranged edits, not whole buffers.
- Apply plugin updates at most once per frame.
- Use typed structs on hot paths.
- Limit every message to `max_message_len` (8 MiB).

**Why:** streaming tokens costs the same in both formats (25 µs against 24 µs per round trip in a benchmark). MessagePack only wins on payloads of megabytes, which ranges avoid. MCP, ACP and LSP are JSON-RPC too, every language can read JSON, and logs stay readable.

**Rejected:**
- MessagePack only: every plugin needs a library, and logs are unreadable.
- JSON and MessagePack: a second codec to maintain and test.
- One JSON message per line: the reader has to scan for line breaks, and the LSP codec can't be reused.
