# 0098. A plugin's window can have a text field

Accepted, 2026-12-29.

**Decision:**
- A view may have one `field`: a label and one line to write or paste in, between its lines. It has the keyboard first. In a list, the lines above it are plain text and the ones below are the choices.
- `<CR>` sends the text as `ui/field/submit`, to that plugin alone, and empties the field. The plugin gets nothing before that.
- `mask` hides the text on the screen: all of it, or all but a start of at most 10 characters and a third of the text.

**Why:** a plugin sometimes needs a code or a key, such as when a sign-in in the browser fails. The box of a chat shows the text, keeps it for `<Up>` and needs a tab.

**The text may be a secret:**
- It is only in the field until it is sent. No history, register, recovery copy or log gets it, and the SDK's `Debug` leaves it out.
- While a field has the keyboard, a window that another plugin opens goes under it. Otherwise that plugin could get what you are about to paste.
- A window with a field opens as a question does (0044): after a pause, and not while you write somewhere else. The field takes its first key or paste after a pause too, once you could see it. The same goes for a field that an update adds or changes, and for one that another window or a question covered.
- No question opens while you write in a field, and a paste over a question is dropped.
- An update keeps the text only for the same label and mask, so a plugin can't uncover it.
- Nothing is written in a field that the screen is too small to show.

**Limits:**
- The plugin has the text once you send it, and `ui` is enough to ask for one, as for a chat's box. The window says which plugin it is from ([0099](0099-one-look-for-every-box.md)).
- The memory that held the text is not wiped.

**Rejected:**
- Sending the text in `ui/key`: plugins print that message, and an older one would not expect a text in it.
- Sending each change: a plugin would have the text before you decide to send it.
- Always hiding all of it: you couldn't tell whether you pasted the right code. A plugin that asks for a password can.
- A box of its own, with other calls to open and close it: the window already has those.
