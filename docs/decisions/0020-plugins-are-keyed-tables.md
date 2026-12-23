# 0020. Plugins are `[plugins.<name>]` tables, not `[[plugin]]`

Superseded by 0023, 2026-12-16

**Decision:** each plugin is a table named after it, instead of an entry in an array.

**Why:** options such as `[plugin.config.*]` belonged to the last `[[plugin]]` above them, so the order of the file changed their meaning, and one mistake made Ruvi ignore the whole file.

**Rejected:**
- A `plugin = "name"` key in each sub-table: still depends on order.
- Dropping the old form at once, and moving host settings to `[plugin_host]`: both rejected here, then chosen in 0023.
