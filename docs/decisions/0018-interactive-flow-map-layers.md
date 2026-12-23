# 0018. Layers and focus in `ui/flow` maps

Accepted, 2026-12-14

**Decision:** optional fields, so old plugins keep working:
- Nodes: `group` and `tags`. Edges: `tags` and `style`, which maps to theme colors.
- Flow: `filters` and `activeFilter` (`null` shows all).
- A filter dims what it doesn't match. A focused node keeps itself and its neighbors bright. A legend explains the colors.

**Why:** large maps stay readable, and every frontend shares the logic.

**Rejected:**
- A Mermaid or SVG renderer in the core: heavy, breaks in a terminal, and duplicates navigation.
- Colors in the protocol: every color comes from the theme.
- One flow per layer: loses the position on every switch.
