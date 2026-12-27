# 0067. One process of Ruvi's manages the plugins' services

Accepted, 2026-12-27. Adds to 0066, and later replaces how it starts a service.

**Decision:**
- **`ruvi --services`:** one process for each user will start the plugins' services, each in a sandbox, side by side. It is a mode of the same binary, with one thread and no new crate. No release runs a service before that works.
- **This first step is only its life.** It starts nothing and takes no request.
- **When it runs:** a plugin's first `service/start` starts it, on a worker thread, never before the first frame. A window with a plugin that may use a service joins it if it runs. A user without such a plugin never has it.
- **When it ends:** a window that uses it is an open connection, so one that crashes counts as closed. The process ends when no window is connected and no service is at work, or when no window came in its first 10 seconds.
- **One for each data directory** (so one for each user, unless they have several): a lock held until it ends, which the system frees after a crash. The next one replaces the socket left behind.
- **After an update:** both sides first say their protocol and version. With no service at work, it gives way to a newer Ruvi that will start another. With one at work, it goes on serving windows of the same protocol, which ask again at each `service/start`, and a window of another protocol is told which version still runs. It never gives way to an older Ruvi, so two versions can't end each other's process in turns.
- **Who may connect:** programs of the same user (`SO_PEERCRED`) that know its key. Each process writes a random key in a file beside its socket. Both are `0600` in a directory only the user can change, in `$XDG_RUNTIME_DIR`, which no sandbox mounts. Two cases need more:
  - Without bubblewrap a plugin can connect to any socket of the user, but Landlock keeps it from reading the key.
  - A read-only folder doesn't stop a program from connecting, so in a project that holds that directory plugins lose the project.
- **What it believes:** nothing about permissions comes in a message. Permissions will be read from the user's own files, so a window with another config directory is refused.
- **What it keeps from the window:** only the short environment of plugins and `XDG_RUNTIME_DIR`. It leaves the terminal and the project's folder.
- **Its only thread must never wait for a folder of a project:** one on a network can hang.

**Why:** something outside the sandboxes must make them, because a sandboxed program can't make its own (0015), and it must outlive the window that asked. It has the user's rights, so it must be small and hear little.

**Limits:**
- Linux only, like the sandbox.
- The user and the key don't tell a window from another program of that user outside a sandbox. Such a program can already do all that the user can.
- Windows with another `$XDG_RUNTIME_DIR` can't reach the process, nor can new ones if the system removes that directory while a service works, as some do after the last logout. They say so until it ends.
- Files that Ruvi's own parent left open for it, such as a script's pipe, stay open in the process too. Closing them needs `unsafe` code.

**Rejected:**
- A binary of its own: it could be of another version than Ruvi, and must be installed too.
- systemd: see 0066.
- Ending the old process at once after an update: its sandboxes end with it, and so would the agents' work.
- The socket in the data directory: a project there would open it to plugins.
