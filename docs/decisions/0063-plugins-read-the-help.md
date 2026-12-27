# 0063. Plugins read the help

Accepted, 2026-12-27.

**Decision:**
- **A plugin reads Ruvi's documentation with `help/topics` and `help/keys`:** the pages of `:help`, the keys in effect, and the commands plugins added. An agent can then answer "how do I do this in Ruvi?" for the version and the keys the user has.
- **It needs a capability of its own, `help-read`,** which gives nothing else. No other capability gives it.
- **Nothing the user wrote in `config.toml` is sent.** What a key does is said in Ruvi's words or its plugin's. A key bound to a command line says only the command's name, and only when Ruvi knows that command.
- **Defaults that changed are listed too,** because the pages name the default keys.

**Why:** the pages alone are wrong for someone who changed their keys. What a plugin reads can go to an AI company, and `config.toml` can hold paths and secrets. A permission of its own lets the user see and refuse that by itself.

**Rejected:**
- Making it part of `editor-read`: no setting to change, but the user couldn't allow or refuse the documentation by itself.
- Sending the text of `:help keymaps`: it shows whole command lines and the user's own descriptions.
- Searching inside Ruvi: a plugin that keeps a copy can answer with Ruvi closed.

**Limit:** an older Ruvi refuses a plugin whose manifest asks for `help-read`, as with every new capability. Ruvi's release comes first.
