# 0127. The current tab stands apart, and a tab has one mark

Accepted, 2026-12-30. Amends the look of the tabs in [0048](./0048-every-file-is-a-tab.md).

**Decision:** the bar of tabs is mostly air, and only what matters has a shape.
- **The current tab is set apart:** a thin stripe in the color of its block, a gap, then the block. No other tab has a stripe or a divider, except the preview tab.
- **The tab under the mouse has the same shape,** in the color of the hover, with the close icon at the end of its name. In `ruvi-dark` and `ruvi-light` that is the color of a chosen row (Rue, 2026-12-31). It ends when the pointer moves off the bar, at the next key, or when the window loses the focus: Alacritty doesn't say when the pointer leaves its window.
- **One mark per tab, after its name:** the number of errors as a small block, or else `●` when there are unsaved changes. The close icon takes the mark's place while the mouse is over the tab.
- **The preview tab keeps its signs** (Rue, 2026-12-30): a dotted stripe `┋`, the word `preview` that types itself, and an italic name. It has them also when it is not the current tab. Beside the current tab the dots have the color of its block, or of its name in a theme whose block is too faint for dots on the bar.
- **Nothing before the name.** The number of windows is gone: in the terminal a tab almost always has one (0051).
- The open-files list uses the same `●`.
- **The statusline follows:** the stripe and the gap stand only beside the mode, at the left; the position at the right is a plain block. What is about the file comes after its name: `●`, then errors and warnings as blocks, then Git's counts in their colors. The search count is no longer part of the position.
- Folder icons have a color of their own, `folder` in `[file_icons]`. A theme that leaves it out keeps the color of Normal mode.

Every tab keeps the room of the dot and the close icon, so neither a first edit nor the mouse moves a tab. An error count takes a little more, so tabs move when errors come or go, and above nine it says `9+`.

The theme keys `tabline_indicator_fg`, `tabline_inactive_indicator_fg` and `tabline_count_fg` have nothing left to color. A theme that sets them still loads. `tabline_preview_fg` colors only the word `preview`. `tabline_hover_fg` is new, because a hover can now be light under dark text.

**Why:** Rue found the bar confusing: each tab had a divider, a mark, a count and a sign before its name. Errors win over unsaved changes because a file with errors needs work, and Ruvi asks before it closes a file with unsaved changes, whichever way it is closed.

**Without colors** (`NO_COLOR`) the current tab is in reverse video, and the count has a letter, `E2`.

**Rejected:**
- Every tab a block of its own: as much on the bar as before.
- A preview tab that is only italic: the simplest, but Rue wants its mark and word.
- Two marks at once, unsaved and errors: tabs grow, and the bar fills up again.
