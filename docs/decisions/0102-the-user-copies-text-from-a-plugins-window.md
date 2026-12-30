# 0102. The user copies text from a plugin's window

Accepted, 2026-12-29.

**Decision:**
- A view may name one of its lines as text to copy, and one choice of its list that copies it. Ruvi copies that line, whole, when the user presses the choice, clicks the text or presses `y`.
- Ruvi marks the text as selected and says in the message line that it copied it.
- No message of the protocol lets a plugin write the clipboard, read it or a register, or make Ruvi paste. A plugin that should do any of that on its own will need a permission for it, off until the user gives it in `config.toml`.

**Why:** the address of a sign-in is longer than a window is wide. Selected with the mouse in the terminal, it comes with the border and line breaks.

**What keeps it safe:**
- Only a line of the window is copied, only while some of it is on the screen, and always in Ruvi's own style, so a plugin can't hide it.
- A line with a control or invisible character is refused. Without a line break, a text pasted in a shell doesn't run by itself.
- The plugin isn't told that the user copied, only that the choice was pressed, as for any choice.

**Where it goes:** the system's clipboard, also when `clipboard` in `config.toml` keeps yanks out of it, because the user asked for this one. It doesn't go in a register. When the system's clipboard can't be reached, Ruvi asks the terminal to copy (OSC 52). The terminal doesn't answer, so the message says only that it was asked.

**Limits:**
- The plugin writes the words of the choice, so it could call it something else. The key legend, the mark and the message still tell the user.
- In a small window a long text may need scrolling to be read whole.
- Clipboard managers keep what is copied, as with any other copy.

**Rejected:**
- A call that copies: a plugin could replace what the user copied, at any time.
- Copying what the plugin sends with the choice, apart from the lines: it could differ from what the window shows.
- Selecting any text of a window with the mouse: more to build, and a long address would still come in pieces.
