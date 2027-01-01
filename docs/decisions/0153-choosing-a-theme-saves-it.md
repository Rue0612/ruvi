# 0153. Choosing a theme saves it in `config.toml`

Accepted, 2027-01-01

**Decision:** `<CR>` in the list of themes (`<leader>st`) also writes `theme` in `config.toml`.
- **Only that key, and only then.** Comments, order and every other option stay as they are. Moving in the list or leaving it writes nothing, and neither does choosing the theme the file already means.
- **No plugin or agent can ask for it.** The request exists only inside Ruvi, for a row that the user chose.
- **Ruvi doesn't write a file it can't read:** broken TOML, or another `config_version`. The theme then stays until Ruvi closes, and the message says why.
- The file is replaced in one step, as a migration does ([0026](./0026-config-version-and-migrations.md)). A link stays a link. Other open Ruvis read the file again and change too.

**Why:** who chooses a theme wants it tomorrow too. [0019](./0019-home-screen-is-a-plugin.md) says that Ruvi doesn't edit a user's file on its own; here the user asks for it.

**Rejected:**
- Only until Ruvi closes, with a line to copy: a step that everybody has to take.
- The choice in a file of Ruvi's own: two places would say which theme it is.
- A copy of the old file each time: one value changes, and the copy would replace the one a migration kept.
