# 0003. Real-time plugin writes through text streams

Accepted, 2026-12-12

**Decision:** `editor/stream/open`, `write` and `close` let a plugin write text as it is generated.
- Ruvi tracks the position with an extmark and applies writes once per screen update.
- All writes of a stream are one undo step. `cancel` removes them.
- A plugin only touches its own streams, 16 at most. A stream ends when its buffer closes or its plugin stops.

**Why:** Ruvi owns the position, so a write never fails because the user or another agent edited elsewhere.

**Rejected:**
- One `editor/edit` per chunk: one undo step each, and a stale version whenever someone else types.
- A `stream` tag on `editor/edit`: still carries versions and positions, so it still fails.
