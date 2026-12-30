# 0113. A plugin can read the look of the terminal

Accepted, 2026-12-30. Adds to [0069](./0069-the-sandbox-of-a-plugins-service.md).

**Decision:** a capability, `terminal-look`, for plugins and their services.
- **What it gives:** read `~/.config/alacritty`, `~/.config/fontconfig`, `~/.local/share/fonts` and `~/.fonts`. Nothing to change, to run or to see beside them.
- **The list is Ruvi's.** Another terminal is one more folder in `HOME_LOOK_DIRS`, never a path that a plugin names.
- **Links:** one of the user's is followed, as to dotfiles. One that a plugin could change, or that leads to the home folder, isn't.
- **A service starts without it,** unlike the others: it only changes how something looks. Ruvi doesn't ask for it when it says what to write.

**Why:** the harness's agents test programs with a screen, and need a real picture of what the user would see (Rue, 2026-12-30). It comes from the user's terminal, opened on a hidden display inside a sandbox, and a sandbox sees nothing of the home folder.

**Limits:**
- Whatever has it can read all of these files. A password in the terminal's settings would be there too.
- `$XDG_CONFIG_HOME` and `$XDG_DATA_HOME` don't move these folders.

**Rejected:**
- Paths that the user lists: easy to give too much, and each one would have to find them out.
- A copy of the settings that Ruvi makes: they name other files, and a copy gets old.
- Part of `exec`: every service that runs programs would read them.
- A service that stops without it: everyone would have to allow it for something few use.
