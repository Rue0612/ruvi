# 0076. A plugin is told the room of its view

Accepted, 2026-12-28.

**Decision:**
- `ui/open` answers with `cols` and `rows`, the room for content in the view, and `ui/resized` tells each new size.
- The plugin lays its lines out. Ruvi still wraps what doesn't fit.

**Why:** a plugin that lines up columns can't choose their widths without knowing the room, and only Ruvi knows it: it comes from the terminal, the settings and the keys of the view.

**Limits:**
- The first content is written before the size is known, so a plugin that depends on it sends an update right after `ui/open`.

**Rejected:**
- Marking a text that Ruvi may shorten: it covers only one kind of layout.
- Sending the screen's size, as `home/show` does: the plugin would have to copy how Ruvi sizes and pads a view.
