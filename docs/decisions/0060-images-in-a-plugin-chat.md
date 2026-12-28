# 0060. Images in a plugin's chat

Accepted, 2026-12-27.

**Decision:**
- **A text box takes images only when its plugin asks** (`ui/input/open` with `images`). `ui/input/submit` then lists their paths.
- **The user adds them:** `<C-v>` pastes the copied image, and a file path in the text goes too. Both show under the text before sending.
- **Ruvi reads the clipboard with the user's program** (`[images] paste`), which writes PNG.
- **Content decides what an image is.** PNG, JPEG, GIF and WebP, with a name that agrees. No SVG: it can carry scripts.
- **An agent's image is a chat block** of kind `image` naming the file. Ruvi reads what it is and opens it, with `[images] open`, only on the user's `<CR>` or click.
- **An agent's image comes only from folders the plugin reaches:** the project, the plugin's data folder, the folders of the tabs it opened, and the images the user sent to that plugin. Links that lead out of them are refused, and the card says the file is outside.

**Why:** a screenshot is usually only copied, and a saved file is easiest by its path. Showing each image before it goes keeps the user in charge of what a plugin gets.

**Rejected:**
- The plugin reads the clipboard: it can't start programs, and it would see whatever is copied, not just what the user pasted.
- The `image-data` feature of `arboard`: it brings an image library for one PNG that `wl-paste` and `xclip` already write.
- Only paths, or only pasting.
