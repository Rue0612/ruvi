# 0121. The parts of a program, seen two ways

Proposed, 2026-12-30. The look is accepted (Rue). Adds to [0116](./0116-one-flow-seen-three-ways.md) and [0117](./0117-a-timeline-has-folders.md).

**Decision:** a plugin can send the parts of a program, with who uses whom, and Ruvi shows them in two ways that `<Tab>` switches between.
- **By module** (`layout: "modules"`): the folders, then what is in one, then one part. Each step shows one kind of thing, and `-` goes back.
- **One part alone** has those that use it over it and those it uses under it, with what the plugin says about it (`detail`) in a box beside it. Nothing else is on the screen, so each line can be followed.
- **From above** (`layout: "grid"`): every part, without folders, each in the cell its `place` says. Only the lines of the selected part show, and the view goes where most of them are.
- **Direction is the kind of line, not a color:** dashed comes in, solid goes out. Color stays for the selected card and for what the plugin marks.
- **A folder and a part look different:** a folder has a tab and a `/`; a part has a bar.
- **Folders and places are the plugin's.** Ruvi only draws them, from the fields a timeline and a map already have: `folders`, `folder` and `place`.
- **`o` is free on a map of cards.** It has no minimap, so the key did nothing there.

**Why:** all the parts with all their lines can't be read, even with thirty parts. One question at a time can: what is in here, what does this one use, who uses it.

**Rejected:**
- Every line at once, or fainter ones for the cards not selected: the lines of the chosen part got lost among them.
- Folders that open in place on the big map: what is a folder and what is a part was not clear, and the rest moved each time.
- Red for one direction and blue for the other: red reads as an error, and nobody guesses which is which.
- Ruvi placing the parts by itself: a small change to the code would move most of them, and the user would lose their way.
