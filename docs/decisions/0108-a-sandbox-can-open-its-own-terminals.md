# 0108. A sandbox can open its own terminals

Accepted, 2026-12-29. Adds to [0068](./0068-a-service-asks-for-smaller-sandboxes.md) and [0034](./0034-plugin-system-call-filter.md).

**Decision:** a service may ask for a sandbox with `terminals`. The program in it can then open terminals, to run another program in one and read its screen. Without the option there are none, as before.

- **Only its own.** bubblewrap gives each sandbox a new `/dev/pts`, and the rule covers that folder and `/dev/tty`, the terminal a process is already in. Nobody inside sees a terminal of the computer or of another sandbox, and nobody outside sees these.
- **Checked before the program starts.** Ruvi's program in the sandbox looks at `/dev/pts` itself: it must be the kernel's file system of terminals, with no terminal in it. Otherwise nothing runs.
- **They end with the sandbox,** like every process in it.
- **The rest stays closed:** the network, the files and the other devices.
- **No plugin or service can change the line discipline of a terminal** (`TIOCSETD`, not permitted). It makes the kernel load old serial protocols, where flaws were found before, and a program with a screen doesn't need it.

**Why:** an agent has to see the program it works on. A program with a screen, Ruvi included, only starts in a terminal, and so do the tests of such programs.

**Rejected:**
- A terminal made outside and passed in: the program could reach whatever else holds it, and Ruvi passes on only pipes and plain files.
- Terminals in every sandbox: most programs need none, and it is more of the kernel to reach.
- A permission of the plugin: the terminals are new and lead nowhere, as with `loopback`.

**Limits:**
- Terminals are counted for the whole computer. A program can use up those that sandboxes may have, but the kernel keeps some for the terminals outside.
- An older Ruvi refuses a request with `terminals`, and accepts one without it.
