# 0105. A typed line can run a program

Accepted, 2026-12-29.

**Decision:**
- **`:!`, `:[range]!` and `:r !` run a program with the user's `$SHELL`,** outside the sandbox, like a terminal. `/bin/sh` stands in when `$SHELL` is missing or not a full path.
- **Only a line typed at the `:` prompt and confirmed with Enter may.** The engine marks such a line with `Typed`, which nothing outside `ruvi-modal` can make. A line from a plugin, an agent, a shortcut, a macro, `:g` or `:norm` is refused, and a line break in a paste is never an Enter.
- **Nothing in the project adds to the command.** `%` stays a `%`, and Ruvi says so when one stands by itself. There is no question in an untrusted folder: the user typed the command.
- **The program has no keyboard,** and one that asks the terminal for it is ended. Ctrl-C ends the program and its process group: `SIGINT`, then `SIGKILL` after half a second. There is no time limit. Past 64 MiB of output it is ended too.
- **A program that fails changes no text.** One that works is one undo step.
- **The output of `:!` opens in a read-only view,** where control characters show as codes (0037).
- **`:cd` changes only the working directory.** Files and the project are kept by their full paths, so the project, what plugins may read and which folders are trusted stay as they were. `editor/state` tells plugins the new folder's name, not what is in it.

**Why:** filtering lines through `sort` or `jq` is part of editing in Vim. The danger is a command that the user didn't write, so the way in is one place, which the compiler guards, and not a question that people learn to accept.

**Rejected:**
- A sandbox: these are the user's own commands, and they need the user's files and network.
- Replacing `%` like Vim: the name of a file from a cloned project would become part of a shell command.
- Changing the text when the program fails, like Vim: the lines would turn into an error message.
- Letting shortcuts run programs: `config.toml` can come from copied dotfiles. It can be added when someone needs it.
- A `shell` option: `$SHELL` is already that setting.
- `:w !{command}` and `!{motion}`: not needed yet. [0151](./0151-more-ways-to-give-lines-to-a-program.md) adds them.
