# 0002. Plugin state events, at most one per screen update

Accepted, 2026-12-12

**Decision:** plugins can subscribe to `TextChanged`, `CursorMoved` and `ModeChanged`. Ruvi sends at most one of each per screen update. They carry no text; the plugin reads what it needs with `editor/text`.

**Why:** fast typing never floods a plugin, and messages stay tiny.

**Rejected:**
- No state events: plugins would poll the buffer.
- One event per change, like Neovim's `on_bytes`: one message per key, with the text in each.
