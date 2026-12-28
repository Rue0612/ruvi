# 0082. The text of a plugin's option can be in a file

Accepted, 2026-12-28

**Decision:** `rules = { file = "~/rules.md" }` in `[plugin.<name>.config]` stands for the text of that file.
- It works for every plugin and any option directly in `config`, also in an entry of `projects`. Only a table with `file` alone counts.
- Ruvi reads it when it starts the plugin or its service. They get the text as if it were in `config.toml`, and never the file or its path.
- It has to be a plain UTF-8 file of at most 32 KiB, with a full path or one with `~/`. Otherwise neither the plugin nor the service starts, and the message says why.

**Why:** a long text, such as the user's rules for AI agents, is easier to write in a file of its own. The plugin's sandbox doesn't show the user's home, so only Ruvi can read it.

**Safety:**
- Only the user's `config.toml` names a file. Nothing in a plugin, its manifest or a project chooses what Ruvi reads.
- A link in the project or in a plugin's data on the way to the file stops the start. Links of the user elsewhere are followed, as in [0074](./0074-a-service-gets-the-users-git-ignore-rules.md).

**Limits:**
- A change of the file counts from the next start.
- Who can change the file, or a folder on the way to it, chooses the text. A plugin with `project-write` in the user's dotfiles can.

**Rejected:**
- The manifest says which options are paths (`rules_file = "~/rules.md"`): an update of a plugin could turn an option that is only a text today into a file that Ruvi reads for it. An older Ruvi would also refuse the manifest.
- Showing the file in the sandbox: the plugin would learn its path, and each one would need its own code and limits.
- Starting without the text and a warning: agents would work without the user's rules.
