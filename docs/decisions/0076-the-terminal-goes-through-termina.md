# 0076. The terminal goes through termina

Accepted, 2026-12-28.

**Decision:**
- `termina` replaces `crossterm` for the terminal: raw mode, size, keys, mouse and paste. Only `ruvi-tui/src/tui` knows it.
- A reply of the terminal to a query is never typed text. `map_terminal_event` drops it.
- Ruvi writes the escape codes that turn its modes on and off itself (`ENTER_MODES`, `LEAVE_MODES`).
- On Windows, input comes as escape codes, `termina`'s default. The `windows-legacy` feature stays off.

**Why:** `crossterm` 0.29 gave the terminal's replies to Ruvi as pressed keys, so a late reply was typed into the open file. It also kept a core busy after the terminal had gone. `filedescriptor`, `winapi` and 12 more packages leave with it.

**Limits:**
- In a terminal without the Kitty keyboard protocol, Alt+] and Alt+Shift+P send the start of a reply. `termina` 0.4 then waits for the end of that reply, and no key works until it comes. Ctrl+G ends the wait.
- Keys typed before Ruvi has opened, or before it is back from Ctrl+Z, are dropped: `termina` empties the input when it turns raw mode on.
- On Windows, a terminal without that protocol tells fewer key combinations apart than before. Pasting as one block works there now.
- `termina` is young, and one person publishes it.

**Rejected:**
- Keep `crossterm`: its development version still types the replies.
- `termwiz`: its last release is from March 2025, and it needs `filedescriptor`.
- `termion`: no Windows.
- Our own: reading a Windows console needs `unsafe`.
