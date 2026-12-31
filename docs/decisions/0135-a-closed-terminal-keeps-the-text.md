# 0135. A terminal that closes keeps the unsaved text

Accepted, 2026-12-30

**Decision:** when the terminal closes (`SIGHUP`) or the system asks Ruvi to end (`SIGTERM`), the event loop writes the recovery copies (0043) at once, stops what Ruvi started and quits with code 1, as Neovim does. The next time the file opens, Ruvi offers the text back.
- The same happens when Ruvi can't read from the terminal or draw on it anymore.
- After 10 seconds the signal ends Ruvi anyway, so one that hangs never stays behind.
- `SIGKILL` and a power cut can't be caught: they still lose up to 2 seconds.

It uses the `signal-hook` crate, in the version `termina` already brings, without its default features. The handler only writes a byte to a socket, and a thread waits for it.

**Why:** closing the window lost what was typed in the last 2 seconds.

**Rejected:**
- `rustix` offers no signals, and `nix` needs `unsafe` for them.
- `signalfd`: the programs Ruvi starts inherit the blocked signals, and then ignore a request to end.
- `ctrlc`: one handler for Ctrl-C and for the terminal that closes.
- Tokio's signals: they use the same code underneath, and the event loop has no Tokio.
- Writing the files themselves: the user didn't ask to save.
