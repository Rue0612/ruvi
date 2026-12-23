# Key Reference

Quick lookup of every default key by mode. Details are in the linked topics.
`<leader>` is Space (change it with `leader` in `config.toml`). Every key here can be changed or disabled: `:help config` (Keymaps). `:help keymaps` lists the keys in effect now.

## Normal mode

- `<leader>q` — Open the buffer's diagnostics in the location list (`:help lsp`)
- `<leader>uw` — Toggle line wrap
- `<leader>z` / `<leader>Z` / `<leader>O` — Toggle fold / close all folds / open all folds (`:help folds`)
- `<leader>tt` — Open external terminal in current file directory (`:help external_terminal`)
- `<leader>sf` — Search files with the fuzzy picker (`:help picker`)
- `<leader>sg` — Search the project's text live (`:help picker`)
- `\` — Toggle the file tree (`:help file_tree`)
- `<Esc>` — Clear search highlight
- `<C-Left>` / `<C-Down>` / `<C-Up>` / `<C-Right>` — Focus split window
- `<S-Tab>` — Switch to the previous window in any tab, like Alt+Tab; quick presses go further back (`:help window-switch`)
- `<C-z>` — Suspend Ruvi
- `<C-w>s` / `<C-w>v` / `<C-w>c` / `<C-w>q` / `<C-w>o` — Split, close, only (`:help splits`)
- `<C-w>w` / `<C-w>W` / `<C-w>h` / `<C-w>j` / `<C-w>k` / `<C-w>l` — Move between windows
- `<C-w>=` / `<C-w><` / `<C-w>>` / `<C-w>+` / `<C-w>-` — Resize windows
- `gt` / `gT` — Next / previous tab
- `]c` / `[c` — Next / previous diff hunk
- `]d` / `[d` — Next / previous diagnostic, with a float (`:help lsp`)
- `K` — Hover documentation float (`:help lsp`)
- `grd` / `gd` / `grD` / `grt` / `gri` / `grr` — Go to definition / declaration / type definition / implementation, list references (`:help lsp`)
- `grn` — Rename the symbol under the cursor (`:LspRename`, `:help lsp`)
- `<leader>f` — Format the buffer with the language server (Normal and Visual mode, `:help lsp`)
- `gra` — Code actions at the cursor or selection (Normal, Visual; `:help lsp`)
- `<C-w>d` — Float with the diagnostics of the cursor line (`:help lsp`)
- `/` / `?` / `n` / `N` / `*` / `#` — Search (`:help search`)
- `:` — Command line (`:help ex`)
- `u` / `<C-r>` / `.` — Undo / redo / repeat
- `q{reg}` / `@{reg}` / `@@` — Record / replay macro
- `p` / `P` — Paste after / before the cursor
- `zc` / `zo` / `za` / `zR` / `zM` — Close / open / toggle fold, open all, close all
- `zz` / `zt` / `zb` — Cursor line to center / top / bottom
- `<C-d>` / `<C-u>` / `<C-f>` / `<C-b>` — Scroll half / full page
- `<C-e>` / `<C-y>` — Scroll one line down / up
- `sa` / `sd` / `sr` — Surround add / delete / replace (`:help surround`)

Movement, operators, text objects and marks: `:help motions`, `:help editing`.

## Insert mode

- `<Esc>` / `<C-[>` — Back to Normal mode
- `<BS>` / `<CR>` — Delete before cursor / split line with auto indent
- `<Tab>` / `<C-y>` — Accept the selected completion (menu open; `:help lsp`)
- `<C-n>` / `<C-p>` / `<Down>` / `<Up>` — Next / previous completion (menu open)
- `<C-e>` — Hide the completion menu until the next typed character
- `<C-space>` — Open the completion menu
- Auto pairs and filetype rules: `:help autopairs`

## Visual mode

- `v` / `V` / `<C-v>` — Character / line / block selection
- `o` / `O` — Swap anchor and cursor
- `I` / `A` — Block insert / append (block mode)
- `gv` — Reselect last selection
- `sa{char}` — Surround the selection
- `<C-Left>` / `<C-Down>` / `<C-Up>` / `<C-Right>` — Focus split window

## Command-line mode

- `<CR>` — Run the command
- `<Esc>` / `<C-c>` — Cancel
- `<Up>` / `<Down>` — Older / newer history
- `<BS>` — Delete the character before the cursor

## Long messages

A message that does not fit on the bottom row (an error, a plugin
notification, a message with several lines) wraps over the rows above it,
like Vim, with "Press ENTER or type command to continue" under it:

- `<CR>` / `<Space>` / `<Esc>` / `<C-c>` — Close the message
- Any other key — Close the message and run the key (`:` opens the command line)

A message taller than the screen shows one page at a time above `-- More --`:

- `<Space>` / `f` / `<PageDown>` / `<C-f>` — Next page
- `b` / `<PageUp>` / `<C-b>` — Previous page
- `j` / `<CR>` / `<Down>` — One line down; `k` / `<Up>` — one line up
- `d` / `u` — Half a page down / up
- `g` / `G` — First / last page
- `q` / `<Esc>` / `<C-c>` — Close the message; `:` — close it and open the command line

Theme key: `more_msg_fg` (the two prompts).

## File tree

Keys while the tree is focused are listed in `:help file_tree`.

## Quickfix window

- `<CR>` — Jump to the entry under the cursor

## Key hints

After `<leader>` Ruvi shows the available keys (`:help which-key`). Groups:
`<leader>s` Search, `<leader>t` Terminal, `<leader>o` Opencode,
`<leader>a` Antigravity, `<leader>u` UI toggle, `<leader>h` Harness (plugin
review, below), `gr` LSP actions.

## Plugin review

A plugin review opens in a tab of its own: the text before the change on
the left, read-only, and the proposed text on the right, in diff mode. In
the inline view the proposed text is alone, with the deleted lines drawn
above the lines that replace them (they are not part of the text). Edit
the proposal like any buffer; it is never written to a file, and your file
changes only when you finish with accepted changes. Every key is in
`[keymaps]`:

- `]c` / `[c` — Next / previous change; past the last change of a file,
  the next file
- `<leader>hah` — Accept the change under the cursor
- `<leader>hrh` — Reject the change under the cursor: the command line opens
  on `:ReviewRejectHunk ` for the reason, which goes to the agent with your
  next message (a blank reason rejects nothing)
- `<leader>haf` / `<leader>hrf` — Accept / reject every change of the file
  (accepting asks first when you have not opened every change; rejecting
  asks for the reason on `:ReviewRejectFile `)
- `<leader>htv` — Next view: side by side, inline, then the recommended
  one (the view the plugin asked for); the review bar shows which
- `<leader>hf` — Finish: apply what you accepted and close the review
- `<leader>hq` — Quit: close the review, nothing is applied (closing one of
  its windows does the same)
- `<leader>htm` — Switch between a flow's map tab and its code (the
  review's tab); while a code node's code shows in the map tab, between
  browsing and editing it (`:help map-code`)
- `<leader>hto` — Switch the minimap over a code node's code between the
  level you are in and the whole map (`:help map-minimap`)

## Chat tab (`harness-chat`)

A plugin's chat (the harness's conversation with an agent) has a tab of its
own, drawn by Ruvi: your messages and the plugin's questions, reviews and
permission asks are panels with a line on their left, the agent's text is
plain, and a tool it ran or the end of a turn start with a mark. The
selected block has its own background (`transcript_*`, `:help theme`).
While new blocks arrive the chat follows the last one, until you move. The
keys are in `[keymaps.chat]` and work only there; the mouse wheel scrolls.

| Key | Does |
| :--- | :--- |
| `j`, `<Down>` | Next message (`chat_move`, `:help options`) |
| `k`, `<Up>` | Previous message |
| `gg` | First message |
| `G` | Last message, following new ones |
| `<C-e>`, `<C-y>` | Scroll one line down, up |
| `<C-d>`, `<C-u>` | Scroll half the chat down, up |

## Map tab (`map-tab`)

A plugin's walkthrough (a `ui/flow`) has a tab of its own next to the
review's: the map, a tree drawn left to right from its first node, with one
box for each group of nodes. Each box has a solid line on its left edge in
the color of the node's kind. The keys are in `[keymaps.map]` and work only
in the map tab:

- `h` `j` `k` `l`, arrows — Select the nearest node in that direction
- `]n` / `[n` — Next / previous node in the order the plugin recommends
- `zh` `zj` `zk` `zl`, `Shift` + arrows — Move the view
- `zi` / `zo` — Zoom in / out: furthest out each group is one box with the
  number of nodes it holds, closest in the selected node and its neighbors
  grow until their explanation fits (wrapped at `textwidth`)
- `gg` — The whole map, titles only (groups collapse when it does not fit)
- `zz` — Frame the selected node: grown, with its neighbors, centered
- `<CR>` — Enter the node: a group opens its own map (its nodes only, with
  the trail `Title › Group` on top); a code node shows its code (below);
  another node that points into a review shows it in the review's tab
- `-` — Go up from a group's own map to the whole map (`]n` / `[n` also
  leave the group after its last node)
- `<Tab>` / `<S-Tab>` — Next / previous layer filter (the pills after the
  title)
- `m` — Same as `<leader>htm`
- `o` — Same as `<leader>hto`

A click selects a box or a filter. Closing the map tab closes the
walkthrough.

### Code in the map tab (`map-code`)

`<CR>` on a code node (one that points at a file of a review) shows that
file full screen in the map tab, in place of the map: the proposal, with
its changes marked as in the review's inline view and the cursor on the
first one. Above that change is a note drawn like a map box: the node's
title and its explanation, its left line on the first column of the code
it explains, as wide as its text and wrapped at `textwidth`. The bar under
the code names the node, its file, and whether you are browsing or
editing.

While browsing, the window shows a read-only copy of the proposal and the
map's keys keep working: the arrows, `h` `j` `k` `l`, `]n` and `[n` move
to the next node (its code shows, or the map when it has none), `zj` /
`zk` and `Shift` + up / down scroll the code, `zz` frames the change again,
and `zo` or `gg` bring the map back. `<leader>htm` or `m` switches to
editing: the window shows the proposal itself (the review's draft) with
Vim's keys, and either key again goes back to browsing. In the map tab `m`
replaces "set mark", also while editing; set `m = false` under
`[keymaps.map]` and `[keymaps.map_edit]` to get the mark back. Edits show in the review's
tab, and edits made there show here.

### Minimap (`map-minimap`)

While code shows in the map tab, a minimap sits in the bottom-right corner
over it: the map with titles only (cut short), the links, and the node
whose code shows selected. Its top line gives that node's place in the
order the plugin recommends (`2/5`) and the map's name. It shows the map of
the level you are in, or the whole map; `default_minimap` picks the one it
starts with and `<leader>hto` switches (`o` too while browsing; while
editing `o` opens a line). With `max_minimaps = 2`, inside a group's map
both show, one above the other; `0` shows none. A minimap takes at most a
third of the window's width and height and scrolls to keep the selected
node in view.
