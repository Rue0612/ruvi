# 0037. Invisible characters show their code

Accepted, 2026-12-24

**Decision:** a character that draws nothing, or reorders the text around it, is drawn as its code, `<U+202E>`, in the theme's error colors.
- **Which:** control characters, Unicode's `Default_Ignorable_Code_Point`, the line and paragraph separators, the interlinear annotation marks, and any cluster that would take no column.
- **Emoji stay whole.** A joiner between two symbols and an emoji style after one are part of the emoji. Next to a letter they show their code.
- **Where:** files, reviews, maps, names, messages and questions. One function in `ruvi-core` does it, so the cursor, wrapping and mouse agree with the screen.
- It can't be turned off, and the file never changes.

**Why:** what you review should be what the file holds.

**Rejected:**
- Drop them: the text looks clean when it isn't.
- Neovim's `<202e>` and `^[`: easy to take for text of the file.
- Leave joiners in Persian or Indic text: two names could look the same. The cost is a code inside some words of those languages.
- An option to hide them: one more setting that a review would depend on.
