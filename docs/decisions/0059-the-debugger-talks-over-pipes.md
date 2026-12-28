# 0059. The debugger talks to Ruvi over pipes

Accepted, 2026-12-26.

**Decision:**
- Ruvi starts `codelldb` itself and speaks the Debug Adapter Protocol over its standard input and output.
- The adapter can't run anything through Ruvi: `runInTerminal` and `startDebugging` are always refused.
- The protocol's messages are Ruvi's own small types, in `ruvi-protocols`.

**Why:** a debugger runs any code as you. With pipes, only Ruvi can talk to it, and it ends with Ruvi. The few messages that Ruvi needs don't justify a dependency.

**Rejected:**
- `codelldb --port`: any program or user on the computer can connect to a local port, and nothing asks who it is.
- A crate with the whole protocol: hundreds of types, for a few dozen in use.
