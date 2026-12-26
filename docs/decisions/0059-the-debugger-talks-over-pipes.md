# 0059. The debugger talks to Ruvi over pipes

Accepted, 2026-12-26.

**Decision:**
- Ruvi starts `codelldb` itself and speaks the Debug Adapter Protocol over its standard input and output.
- The adapter can't run anything through Ruvi: `runInTerminal` and `startDebugging` are always refused.
- A session starts only in a trusted folder, and never with a plugin's files, like a language server (decision 0035).
- An expression runs only after the user reads it and says yes, every time. It is never sent as a debugger command.
- The protocol's messages are Ruvi's own small types, in `ruvi-protocols`.

**Why:** a debugger runs any code as you. With pipes, only Ruvi can talk to it, and it ends with Ruvi. The few messages that Ruvi needs don't justify a dependency.

An expression can call the program's functions and run Python as you. Reading the variables doesn't need one.

**Rejected:**
- One yes for the whole session: later expressions would run unread.
- `codelldb --port`: any program or user on the computer can connect to a local port, and nothing asks who it is.
- A crate with the whole protocol: hundreds of types, for a few dozen in use.
