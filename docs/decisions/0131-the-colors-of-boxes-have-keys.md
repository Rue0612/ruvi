# 0131. The box, its found letters and the selected message have keys

Accepted, 2026-12-30. Adds to [0099](./0099-one-look-for-every-box.md) and [0128](./0128-the-selected-row-can-be-a-full-block.md).

**Decision:** three optional theme keys. Left out, as in the built-in themes, everything is drawn as before.
- **`dialog_bg`** is the background of every box. Left out, it is `float_bg` moved 12% toward `fg`.
- **`dialog_match_fg`** is the color of the letters a search found in a list. Left out, each list keeps its own: `statusline_mode_bg`, and `float_border_fg` in the file tree's filter. On a full selected row it still moves until it reaches 4.5:1.
- **`transcript_selected_fg`** is the text of the selected message of a chat. With it the message is a full block of `transcript_selected_bg`, with the stripe and the gap of a selected row.
  - Its texts keep their weight. A row of a list is all bold, but a message can fill the screen.
  - While the user picks an answer of a question in the chat, the answer is the block and the message goes back to `transcript_panel_bg`. Two blocks of one color would not say which answer `Enter` takes.
- **A child theme** that sets the general color a key was picked for, and not the key, has none of that key: `float_bg` for `dialog_bg`, any of `float_bg`, `dialog_bg` and `statusline_mode_bg` for `dialog_match_fg`, and `transcript_selected_bg` for `transcript_selected_fg`.

Two fixes in the boxes themselves:
- **The box of a problem** (`<C-w>d`) writes its first line in `float_fg`, in bold. The bar keeps the color of the severity. This changes the built-in themes too.
- **A question that needs care** keeps its yellow or red bar beside a full selected row. What is left of the bar's column is the gap.

**Why:** white moved 12% toward dark text is gray, so a light theme could not have white boxes, and a search field in the ground's color was not possible either. The color of a mode or of an error is picked to be filled, and may not be readable as text: a dark red has 2.7:1 on a dark box.

**Rejected:**
- A key for the text of the box of a problem: `float_fg` is already the text of every box.
- The error's color moved until it reads: the bar would no longer have the color of the text, and long messages read best in the plain text color.
