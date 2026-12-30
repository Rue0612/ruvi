# 0119. A completed name brings its import

Accepted, 2026-12-30

**Decision:** the completion menu lists names that still need an import, and accepting one adds the import and the name as one change, so one `u` takes back both.
- Servers such as rust-analyzer give the import only when asked for that entry (`completionItem/resolve`), and only for the text the list was made for. So Ruvi asks before it changes the text, and the name waits for the answer.
- When letters were typed after the list came, Ruvi asks for the list again first and takes the same entry from it.
- Nothing blocks: the event loop goes on and only reads no keys. They stay in the terminal and come after the name.
- After half a second, or when the server fails, the name goes in alone and a message says so.
- From that answer Ruvi takes only the edits elsewhere in the file. The text of the name is the one the menu had.

**Why:** Rue's Neovim (blink.cmp) works like this, but waits 100 ms and says nothing when the import is missing. In Ruvi's own code, rust-analyzer answers in 14 to 30 ms, but the list itself can take longer than 100 ms.

**Limit:** a server that is slower than half a second gives no import. Taking the name back with `u` and accepting it again asks again.

**Rejected:**
- Adding the import when it arrives, after the name: rust-analyzer gives nothing once the text changed, and it would be a second change to undo.
- Asking for the import of each entry as it is selected: more work for the server at each key, to save about 20 ms.
