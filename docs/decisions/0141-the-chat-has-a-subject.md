# 0141. The chat has a subject

Accepted, 2026-12-31

**Decision:** a plugin can say what the next messages of its text box are about, such as a goal of the project.
- `ui/input/subject` puts one line over the box: `About`, a short label, the name, and `Backspace` with what dropping it does. The plugin sends plain text; Ruvi draws the line and picks the colors.
- The line stays after a message is sent. Each `ui/input/submit` carries the subject's `id`.
- `<BS>` in the empty box drops it at once, in Ruvi. The plugin learns it from the next message, which has no `subject`.
- A `<BS>` held to delete the text doesn't drop it. Terminals don't tell a held key from presses, so one that comes less than 120 ms after the last counts as held.
- A `user` block of `chat/append` can carry a `subject`, drawn on one line over its text. The block's text is the message alone, so search and copy don't change.
- In a narrow window the key goes first, then the name is cut.

**Why:** the user must see what they are asking about before they send it, and in the conversation afterwards. Rue approved the drawing. One line is the least that says it, and it is beside the text it changes.

**Limits:**
- In an older Ruvi the method is unknown and the plugin gets an error, as with every new method.
- When a box holds one last character, a held `<BS>` can drop the subject: the keyboard waits longer than 120 ms before it repeats the first time.

**Rejected:**
- A field of `ui/input/open`: the subject changes while the box is open, and opening it again would lose the text.
- The statusline: it is far from the text, and already names the mode and what waits.
- The plugin taking `<BS>` with `keys`: it would have to know when the box is empty, and a slow plugin would make the key slow.
- The name inside the text: the user could break it, and it would be sent to the AI as their words.
- A notice when the subject is dropped: the line going away says it.
- An option to turn it off: a plugin only shows it when the user picked a subject.
