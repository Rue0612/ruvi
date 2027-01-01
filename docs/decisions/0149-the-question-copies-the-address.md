# 0149. The question that opens a page can copy its address

Accepted, 2027-01-01.

**Decision:**
- **The question has a third answer, "Copy the address",** between "Open" and "Don't open". It is there when a plugin asks ([0056](./0056-ruvi-opens-the-browser.md)) and for `gx` ([0143](./0143-gx-asks-before-it-opens-a-page.md)). What is selected first stays as it was.
- **It copies as a plugin's window does** ([0102](./0102-the-user-copies-text-from-a-plugins-window.md)): the whole address, to the system's clipboard. Without one, Ruvi asks the terminal to copy it.
- **"Copied" means that the system's clipboard took it.** A terminal doesn't answer, so the message then says only that it was asked.
- **The plugin gets the answer of a no,** `opened: false`. Only the user reads that the address was copied.
- A browser that didn't start is told to the user too, not only to the plugin.

**Why:** the page may have to open somewhere else: in another browser or profile, or on the user's own computer when Ruvi runs over SSH. Decision 0056 rejected copying by hand because a long address breaks over several lines. Ruvi copies it whole.

**What keeps it safe:** only the user's answer copies, and only an address that passed the check of 0056 and that the question shows: plain ASCII, `https`, without quotes, spaces or line breaks.

**Rejected:**
- Telling the plugin about the copy: it has no use for it, and it says more about the user.
- Putting the address in a register when nothing else works: a register the user didn't name would change.
- Asking the terminal what its clipboard holds, to be sure: that reads the user's clipboard, and most terminals refuse.
