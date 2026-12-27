# 0055. Commands work in any case and show in lower case

Accepted, 2026-12-26.

**Decision:**
- **A `:` command runs typed in any case,** built-in or from a plugin: `:packages`, `:Packages`, `:PACKAGES`. An exact name wins over one that differs by case.
- **Only the name is loose.** Arguments, file names, `:s` patterns and `:set` options keep their case.
- **Ruvi shows every name in lower case:** completion, the home, `:help` and messages.
- **Two commands can't differ only by case.** A plugin command that matches a built-in or an earlier plugin's, in any case, is refused.
- **`:tabN` is the exception:** typed exactly, it is Vim's previous tab; any other case is `:tabnext`.
- **The plugin protocol is unchanged:** a manifest still writes `Harness`, and `command/run` still sends it.

**Why:** Ruvi's own commands mixed `:help` and `:Packages`, and the user shouldn't have to remember which.

**Rejected:**
- Vim's rule (plugin commands start with a capital): the capital is what had to be typed right.
- Lower-case names in the manifest: it changes the protocol and every plugin for a matter of display.
