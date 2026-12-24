# 0041. A home tab you write in

Accepted, 2026-12-24. Adds to [0019](./0019-home-screen-is-a-plugin.md), whose drawn home still takes no keys.

**Decision:**
- `tab/open` with `home: true` opens a start screen in its own tab: a logo and one text box, nothing else. The plugin sends the content with `home/update`, and Ruvi draws it from the theme. Any plugin may have one.
- **`<Esc>`** puts a menu in the box's place. Each line has one key, and the text you had comes back with `i`.
- **The box can have keys of the plugin,** such as `<Tab>`, but never one it uses itself.
- **At the start:** the plugin that `home` names may answer `home/show` with this tab. It replaces the empty one, unless you already started working.
- **If a text can't be used,** the plugin gives it back and says why under the box.
- The menu's movement keys are the `home` table of `[keymaps]`.

**Why:** a start screen you type in is one step from a new chat, and Ruvi draws it so every plugin looks the same and none has to handle each key.

**Rejected:**
- The plugin draws it and gets every key: each plugin would rebuild a text box.
- Recent items under the box: a list with a key does it, and the screen stays clean.
- A map of the agents under the box in Normal mode: it needs the whole screen.
- Giving keys to the home view of 0019: it lies over the user's empty buffer, so typing there means editing that buffer.
