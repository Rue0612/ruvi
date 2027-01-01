# Key Reference

Every default key by mode. `<leader>` is Space. Any key here can be changed or disabled (`:help config`, Keymaps). `:help keymaps` lists the keys in effect now.

## Normal mode

- `<leader>sf` / `<leader>sg` — Find files / text (`:help picker`)
- `<leader>sd` — Find a problem in the open files (`:help picker`)
- `<leader>s/` — Find text in the open files (`:help picker`)
- `<leader>/` — Find a line of this file (`:help picker`)
- `<leader>sw` — Find the word under the cursor (`:help picker`)
- `<leader>sh` / `<leader>sk` / `<leader>sc` — Find help / keys / commands (`:help picker`)
- `<leader>ss` — Choose among all the searches (`:help picker`)
- `<leader>sr` — Open the last search again (`:help picker`)
- `<leader>sn` — Find files in Ruvi's config folder (`:help picker`)
- `<leader>st` — Choose a theme, seeing each one as you move (`:help picker`)
- `<leader>s.` — Recent files (`:help picker`)
- `<leader><leader>` — Open tabs (`:help picker`)
- `\` — File tree (`:help file_tree`)
- `<leader>q` — Diagnostics in the location list (`:help lsp`)
- `<leader>f` — Format, also in Visual mode (`:help lsp`)
- `<leader>m` — Open the menu of what is at the cursor, also in Visual mode (`:help right-click`)
- `<leader>k` — Keep this tab (`:help preview-tab`)
- `<leader>uw` — Toggle line wrap
- `<leader>tt` — Open a terminal here (`:help external_terminal`)
- `<leader>z` / `<leader>Z` / `<leader>O` — Toggle fold / close all / open all (`:help folds`)
- `zc` / `zo` / `za` / `zR` / `zM` — Close / open / toggle fold, open all, close all
- `<leader>hp` — List what waits for you in the chats (`:help keys`, Chat tab)
- `K` — Documentation (`:help lsp`)
- `grd` / `gd` / `grD` / `grt` / `gri` / `grr` — Definition / definition / declaration / type / implementation / references (`:help lsp`)
- `gO` — Find a function, type or other symbol of this file (`:help picker`)
- `gW` — The same in the whole project (`:help picker`)
- `grn` — Rename the symbol (`:help lsp`)
- `<leader>uh` — Toggle inlay hints (`:help lsp`)
- `gra` — Code actions, also in Visual mode (`:help lsp`)
- `]d` / `[d` — Next / previous diagnostic (`:help lsp`)
- `<C-w>d` — Diagnostics of this line (`:help lsp`)
- `]c` / `[c` — Next / previous Git change, or diff hunk in a diff (`:help git-signs`)
- `<leader>gs` / `<leader>gr` / `<leader>gp` — Stage / reset / preview a Git change; the first two also in Visual mode (`:help git-signs`)
- `<leader>gS` / `<leader>gR` / `<leader>gu` — Stage / reset every change of the file, undo the last stage
- `<leader>gf` — List the changed files (`:help picker`)
- `<leader>gb` / `<leader>ub` — Who changed this line, in a float / at the end of the cursor's line (`:help git-signs`)
- `<leader>gd` / `<leader>gD` — Diff against the index / the last commit
- `<leader>db` / `<leader>dB` — Put or take away a breakpoint / say when it stops (`:help debug`)
- `<Esc>` — Clear the search highlight
- `/` / `?` / `n` / `N` / `*` / `#` — Search (`:help search`)
- `:` — Command line (`:help ex`)
- `<C-Left>` / `<C-Down>` / `<C-Up>` / `<C-Right>` — Window on that side
- `<S-Tab>` — Last window used, in any tab (`:help window-switch`)
- `<C-w>c` / `<C-w>q` / `<C-w>o` — Close, only (`:help splits`)
- `<C-w>s` / `<C-w>v` — Only say the file is already open: there are no splits (`:help window-placement`)
- `<C-w>w` / `<C-w>W` / `<C-w>h` / `<C-w>j` / `<C-w>k` / `<C-w>l` — Move between windows
- `<C-w>=` / `<C-w><` / `<C-w>>` / `<C-w>+` / `<C-w>-` — Resize windows
- `gt` / `gT` — Next / previous tab; `3gt` goes to the third tab, and `3gT` goes three back
- `u` / `<C-r>` / `.` — Undo / redo / repeat
- `g-` / `g+` — Go to the text before / after, also to one that was undone (`:help undo`)
- `q{reg}` / `@{reg}` / `@@` — Record / replay a macro
- `p` / `P` — Paste after / before
- `sa` / `sd` / `sr` — Surround: add / delete / replace (`:help surround`)
- `gc` / `gcc` — Comment or uncomment (`:help operators`)
- `ZZ` / `ZQ` — Save and close / close without saving
- `zz` / `zt` / `zb` — Put the line at the center / top / bottom
- `<C-d>` / `<C-u>` / `<C-f>` / `<C-b>` — Scroll half / a full page
- `<C-e>` / `<C-y>` — Scroll one line down / up
- `<C-z>` — Suspend Ruvi

Keys that are no command (`gy`, or `<leader>` and a key it doesn't have) do nothing, all of them, and the message line says so.

More: `:help motions`, `:help editing`.

## Insert mode

- `<Esc>` / `<C-[>` — Normal mode
- `<BS>` / `<CR>` — Delete back (one `shiftwidth` in the indent) / new line with indent
- `<Tab>` / `<C-y>` — Accept the completion (menu open)
- `<Tab>` / `<S-Tab>` — Next / previous field of a completion that has them (`:help lsp`)
- `<Tab>` — Indent to the next stop (menu closed): `shiftwidth` before the text, `tabstop` after it
- `<C-n>` / `<C-p>` / `<Down>` / `<Up>` — Next / previous completion (menu open)
- `<C-e>` — Hide the menu until you type
- `<C-space>` — Open the menu
- `<C-k>` — Show or hide the signature of the call you are typing (`:help lsp`)
- `<C-w>` / `<C-u>` / `<C-h>` / `<Del>` — Delete the word before / the text before / the character before / the character under the cursor. The first two stop once where you began to type
- `<C-r>{reg}` — Insert a register, as it is (`:help registers`)
- `<C-o>` — Run one Normal command, then go on typing
- `<C-t>` / `<C-d>` — Indent the line one level more / less
- `<C-v>` — Type the next key as it is, or a character by its code: `<C-v>u00e9`, `<C-v>233`
- `<C-a>` — Insert again what you last typed
- `<C-g>u` — Start a new undo step
- `<Home>` / `<End>` / `<C-Left>` / `<C-Right>` — Start / end of the line, a word back / forward

Pairs: `:help autopairs`.

## Visual mode

- `v` / `V` / `<C-v>` — Characters / lines / block
- `o` / `O` — Swap the two ends
- `I` / `A` — Insert / append on every row (block)
- `gv` — Last selection again
- `sa{char}` — Surround the selection
- `<C-Left>` / `<C-Down>` / `<C-Up>` / `<C-Right>` — Window on that side

## Command-line mode

- `<CR>` — Run
- `<Esc>` / `<C-c>` — Cancel
- `<Up>` / `<Down>` — Older / newer history
- `<BS>` — Delete back

Completion keys: `:help cmdline-completion`.

## Long messages

A message that doesn't fit on the last row is in a box over the rows above. An error is in the error color, with `▲`.

- `<CR>` / `<Esc>` / `<C-c>` — Close
- Any other key, `<leader>` too — Close and run the key

One taller than the screen has pages:

- `<Space>` / `f` / `<PageDown>` / `<C-f>` — Next page
- `b` / `<PageUp>` / `<C-b>` — Previous page
- `j` / `<CR>` / `<Down>` — Line down; `k` / `<Up>` — line up
- `d` / `u` — Half a page down / up
- `g` / `G` — First / last page
- `q` / `<Esc>` / `<C-c>` — Close; `:` — close and open the command line

Theme keys: `plugin_error_fg` for errors; the box has the colors of every dialog (`:help theme`).

## Lists

A quickfix or location list is a panel under the code (`:help window-placement`).

- `j` / `k` — Move down and up the entries
- `<CR>` — Go to the entry under the cursor
- `<Esc>` — Close the list

## Key hints

After `<leader>`, a panel shows the next keys; `<C-d>` / `<C-u>` or the mouse wheel scroll it (`:help which-key`). Groups: `<leader>s` Search, `<leader>t` Terminal, `<leader>o` Opencode, `<leader>a` Antigravity, `<leader>u` UI toggle, `<leader>g` Git, `<leader>d` Debug, `<leader>h` Harness, `gr` LSP.

## Plugin review

A review opens in its own tab, behind the current one (a message says it waits): the old text on the left, read-only, and the proposal on the right. The inline view shows the proposal alone, with deleted lines above. You can edit the proposal. Your files change only when you finish.

A file the change deletes says `(deleted)` in the bar. You read its old text, which can't be edited, and answer it as any other change. If you accept, the file goes to the trash when you finish, where you can get it back. A renamed file shows as a new one and a deleted one, each with its own answer.

When the review comes with a map, opening it shows the map, and you can answer from there with `y` and `n` (`:help map-review`). The keys below are for the review's own tab.

- `]c` / `[c` — Next / previous change, then the next file
- `<leader>hah` — Accept the change
- `<leader>hrh` — Reject it; asks for a reason, which goes to the agent with your next message (a blank one rejects nothing)
- `<leader>haf` / `<leader>hrf` — Accept / reject the whole file (accepting asks first if you haven't seen every change)
- `<leader>htv` — Next view: side by side, inline, recommended
- `<leader>htm` — Switch between the map and the code; in the map tab's code, between browsing and editing (`:help map-code`)
- `<leader>hto` — Switch the minimap between this level and the whole map (`:help map-minimap`)
- `<leader>hf` — Finish. In a project on GitHub, offers to open a pull request with what you accepted (`:help review-pull-request`). Otherwise applies it to your files. Asks first, naming the files, when one can run without you calling it: build scripts, macros and settings, git hooks, editor and AI agent settings, CI jobs. Also asks when files go to the trash, and names them. While a change has no answer, it says how many have none and asks too, because the review ends for them. Every file you accepted changes in is saved, also the ones you have open. If one has unsaved changes of yours, they are saved too, and the question names the file first. Undo takes the change back in the file you have open: save to write that. Nothing is applied when a file changed on disk or is read-only
  - If a file with accepted changes is no longer what the review showed (changed, deleted, created, or now behind a link), nothing is applied and the review stays open. Reject that file to apply the rest
  - A deleted file also stays when it has unsaved changes, when Git ignores it (so has no copy of it), or when it can't be shown whole (binary or too large)
- A plugin can update an open review when your files change, such as after you accept another one. Your answers stay on the changes that are still the same, and so do your edits. Any other change waits for you again
- `<leader>hq` — Quit, applying nothing; closing a window does the same

A plugin can also show a list of texts, such as notes that an agent wrote, for you to keep or leave out. It opens as plain text you can edit, with no diff. The line above each text says whether it is kept: `<leader>hah` keeps the one under the cursor, `<leader>hrh` leaves it out and asks for no reason, `]c` goes to the next one, and `<leader>hf` finishes with those you kept. The bottom of the screen shows these keys.

## Chat tab (`harness-chat`)

A plugin's chat has its own tab, drawn by Ruvi. Your messages, reviews, questions and permission asks are panels; the agent's text, tools and turn ends start with a mark. Work that goes on apart from the chat, such as another agent, is one line with its state at the right: `●` goes on (in the warning color while it waits for you), `✓` ended, `✗` failed, `■` was stopped. It hangs from the answer that started it, or stands alone. The chat follows new blocks until you move. It follows again when you are back at the end. Sending a message goes back to the end, so the chat follows the answer. Keys are in `[keymaps.chat]`. The mouse wheel scrolls, a click selects a message (on a review or a task it also opens it), and a click in the text box writes there.

There are three modes, named in the statusline: **Normal** moves over messages, **Insert** writes in the text box, and **Visual** has messages marked, which your next message replies to.

| Key | Does |
| :--- | :--- |
| `i`, `a`, `I`, `A` | Write a message (Insert); `<Esc>` leaves the box |
| `v`, `V`, `<C-v>` | Mark or unmark the message (Visual) |
| `<Esc>` | Unmark all and clear the search highlight |
| `<CR>` | Open the message: its review, file, question or task |
| `j`, `<Down>` | Next message (`chat_move`, `:help options`) |
| `k`, `<Up>` | Previous message |
| `gg` | First message |
| `G` | Last message, following new ones |
| `yy` | Copy the message, line-wise, as `yy` copies a line |
| `p` | List what waits for you (also `<leader>hp`, in any tab) |
| `<C-n>` | Go to the next thing that waits for you, in the order of the list |
| `-` | Show the chat's card on the map, when it has one |
| `m` | Go to the map of the chat's plugin; `m` there comes back |
| `/`, `?`, `n`, `N`, `*`, `#` | Search the chat as a file, with the same options and history; the message with the match is selected |
| `<C-e>`, `<C-y>` | Scroll one line down, up |
| `<C-d>`, `<C-u>` | Scroll half the chat down, up |

**What waits for you:** the plugin says which messages wait: a review, a question, a permission. A plugin can also list what waits outside the open chats, such as an agent of a team. The statusline shows how many as "N pending"; a click on it, `<leader>hp` or `p` in the chat lists them from every chat. The list filters and moves as the file picker does (`:help picker`), `<CR>` goes to the message and opens it, and `<C-t>` shows its card on the map.

**Where a chat is:** the chat of an agent on a map has one line on top with the way to it, and the keys to the map and to the next thing that waits.

**What a message is about:** a plugin can put a line over the text box that names a subject, such as a goal of the project. Your messages are about it until you drop it: press `<BS>` or `<C-h>` in the empty box. Holding the key to delete your text stops there; press it once more. A message you sent keeps its subject over its text. Search and copy take the text only.

**Questions in the chat:** a plugin's question can show its answers under it, each with its key. It takes no key while you write or while another message is selected. Go to it (`<Esc>` leaves the text box), then:

- An answer's letter picks it, unless `[keymaps.chat]` uses that key. `y` says yes (`[keymaps.dialog]`, `:help config`): on the selected question it wins over copying, and a started copy (`"+`, `3`, Visual mode) keeps its `y`. Numbers pick nothing.
- `<CR>` starts choosing: `j` and `k` move, `<CR>` picks and `<Esc>` goes back.
- A click anywhere on an answer's rows picks it.

An answer's letter comes before it. A long answer takes more rows in a narrow window, and choosing it scrolls until you see it. In a window too narrow to read the answers, the question says so and takes none. A question that asks for a permission has a warning bar and `▲` before its title. The selected message has another background; a plain one also gets a bar.

You can answer once the whole question, its answers included, was on the screen for `question_delay` (`:help options`).

## Map tab (`map-tab`)

A plugin's walkthrough has its own tab: a tree drawn left to right, with a box per group. How its view moves (the mouse drag, the selection kept in the middle, the glide) is the same on every plugin's map, the cards below included. These keys are in `[keymaps.map]`:

- `h` `j` `k` `l`, arrows — Nearest node on that side
- `]n` / `[n` — Next / previous node in the recommended order
- `zh` `zj` `zk` `zl`, `Shift` + arrows — Move the view
- `zi` / `zo` — Zoom in / out: two lines per box, then titles only, then groups only
- `gg` — The whole map, titles only when they fit
- `zz` — Frame the node and its neighbors
- `<CR>` — Open the node: a group's own map, or the node's code. On the first box of a review's map, start with the first change that waits for you
- `y` / `n` — Accept / reject the changes on screen (`:help map-review`)
- `-` — Back from a group to the whole map
- `q` — Back to the review
- A letter or digit in the bar at the bottom — What the plugin can do with the whole map. The keys above come first; a right click on the map shows them all
- `<Tab>` / `<S-Tab>` — Next / previous filter; on a map of cards, the next / previous way to see them
- `m` — Same as `<leader>htm`
- `o` — Same as `<leader>hto`

Each box has its title and a line that says what changed, in the theme's color for that kind of change; a group counts what it holds. The selected box grows to show its explanation. When some boxes don't fit the screen, the map shows the part around the selected one, and each side says how many it hides (`▾ 4 more`).

Click a box or filter to select it. Drag an empty space to move the view with the mouse, also past the edges of the map; zooming or opening another map frames it again. On a map bigger than the screen, moving by the keys keeps the selected box in the middle, and the view stops at the map's edges. A move that isn't a drag glides there, and on a map of cards a card that moves to another place glides to it, with the lines drawn once it arrives (`map_smooth_scroll`, `:help options`). Closing the tab ends the walkthrough.

### A map of cards (`map-cards`)

Some plugins send a map with a project in the middle and its cards around it, such as the agents of `ruvi-harness`. It uses the same keys, with these differences:

- `<CR>` — Open the card. A project, a team or a goal can open its own map. The first line then shows the way to it, and a card there can open a map you came through
- `a` — Everything the card can do, each line with its key. `j` `k` `<CR>` or a click pick one, `<Esc>` closes
- An action that asks for text opens a box beside the card, with its keys on its last line: `<CR>` sends it, `<Esc>` cancels, and it edits like the text box of a chat
- `-`, `gg`, or moving past the edge — Back to all projects
- `-` on the outer map — Close a map that was opened from another one (the last line then shows `- out`)
- `zo` / `zi` — See the map from afar, with narrower cards that say less, or close again. Only on a map that plugins divide into inner maps
- `m` — Go to the chat of that plugin you were in last (`m` in a chat comes back to the map)
- `<Tab>` / `<S-Tab>` — See the same cards as a board or a timeline, when the plugin has them (`:help map-board`), or a program's parts in another way (`:help map-parts`)
- `<C-n>` — Next card that waits for you, also on another map
- `q` — Close the map

A card can have keys of its own. The last line shows every key that works on the selected card, or only `a` when they don't fit. The first line counts the cards that wait for you (`▲ 2 needs you`), those on other maps too. When cards are off the screen, each side says how many (`3 more ▸`).

A project, or a team you went into, can be an open folder that fills the tab. Its cards, such as the teams of a project, stand in rows, and a line over some of them can name what they are for, such as a goal:

- `h` / `l` — The card beside, in the same row. `j` / `k` — The nearest one in the row below or above
- `k` from the first row — The folder itself, when it can do something, such as starting an agent
- `<CR>` on a folder in it — That folder grows and fills the tab
- `-` — Out of the folder. Moving past the edge stays in it, and `zo` does nothing there

When several projects are open, one shows its cards and the others are closed: tabs over it, or folders beside it (`map_folders_layout`, `:help options`).

- `k` from the first row — The open project itself. `-` from any card goes there too
- `h` / `l` — On a project: open the one before or after it
- `<CR>` or `j` — On a project: to its cards. `<CR>` starts on the first that waits for you
- A click on a closed project opens it. `<C-n>` goes to the next card that waits for you in any of them

Those that don't fit are named at the edge. A team fills the tab in any project, and `-` brings the others back.

The lines are on the way of `j` and `k` when they can do something or wait for you. A click on one, or on the name of the folder, selects it.

### A board and a timeline (`map-board`)

A map of cards can have a board too, with a column for each state, such as what waits, what is being done and what is done. It can also have a timeline, with a column for each step, such as what is being done now and what comes after. They are the same cards. The first line names the views, with the one on screen marked, and a click there changes it. The selected card stays the same, and the cards move to their new places (`map_transition_duration`, `:help options`).

- `<Tab>` / `<S-Tab>` — Next / previous view
- `<CR>` — Open the card. On a goal, that is the folder of its team, on the goal's agents
- `<C-n>` — Next card that waits for you
- `m` — To the chat of that plugin
- `j` / `k` — The next or previous card of the column
- `h` / `l` — The nearest card of the next column that has one
- `gg` — The first card. `]n` and `[n` go through the cards, column by column
- `-` — Out of a team, when you came from inside one: its board shows only its cards

On a timeline, an arrow goes from a card to the one that can only start after it. `<CR>`, `a`, `q`, the keys of a card and the mouse work as on a map of cards. Each heading has the number of its cards and stays on screen while they scroll; `▴ 2 ▾ 3` under it are those above and below the screen. A column that doesn't fit is named over the headings, with its number (`Done 4 ▸`).

A timeline can have folders over it, such as the versions of a project. One is open, the line under them says which, and only its cards show:

- `k` or `-` — From the top card to its folder; `-` from any card
- `h` / `l` — On a folder: open the one before or after it
- `<CR>` or `j` — On a folder: to its first card

A line joins the folders that follow one another. A folder whose cards have no step, such as one that is all done, shows them as a list. The cards a folder counts but doesn't show are done. `<C-n>` opens the folder of the card that waits for you. Folders that don't fit are named over the others.

### A map of a program's parts (`map-parts`)

Some plugins map the parts of a program, such as `:Harness code-map` of `ruvi-harness`. The first line names two ways to see them, and `<Tab>` goes from one to the other, on the same part.

**By module** goes in one step at a time:

- `<CR>` — On a folder: what is in it. On a part: that part alone, with those that use it over it, those it uses under it, and what the plugin says about it in a box beside it. On one of these: go to it
- `-` — Back out, one step

A dashed line comes from a part that uses this one, and a solid line goes to a part that it uses. A folder has a tab, and `/` after its name; a part has a bar on its left.

**From above** shows every part, without the folders. Only the lines of the selected part show, and the view goes where most of them are. The last line says what the two kinds of line are, and how many of the cards they go to are off the screen (`+3 off screen`).

`a`, `q`, the keys of a card and the mouse work as on a map of cards. There is no minimap, so `o` is free for the plugin.

### Reviewing on the map (`map-review`)

Each node of a review's map asks about its own changes. The bar at the bottom shows how many you accepted (`✓`) and rejected (`✗`) and how many wait (`·`), with the keys. On the map, each box has its answer: `✓ accepted`, or `✗ rejected` with its title crossed out. `▲ can run` is on a change that has no answer yet, in a file that can run without you calling it. Ruvi finds these files itself. A closed group with one of them has `▲`.

- `<CR>` on the first box — Start: shows the code of the first change that waits
- `y` — Accept what this node is about, and go to the next node that waits
- `n` — Reject it; asks for a reason, as `<leader>hrh` does, and goes to the next
- After the last answer, Ruvi asks whether to open a pull request or change your files. `<leader>hf` finishes earlier, after asking, and `<leader>hq` quits, applying nothing

`y` counts only once the whole change was on the screen, for `question_delay` (`:help options`). If part of it is further down, `y` scrolls there instead, and you answer when you have read it. When the text of a change is different from what you read, you have to see it again.

Changes that the plugin's map doesn't explain are in the group `Not on the map`, which Ruvi makes itself. When two nodes are about the same change, it is accepted after a yes on both.

#### The steps of a review (`map-steps`)

A plugin can tell its review as steps: "When" something happens, on the left, "Then" what follows, on the right. Only the selected step shows its text. Changes that no step has are under `Not explained`, which Ruvi makes itself, and need an answer too. Above the steps, Ruvi says how many of the files that wait can run on their own.

- `s` — Switch between the steps and the map in groups. The same change stays selected, and your answers stay. It answers nothing. `review_map` in `config.toml` says which comes first

`y` and `n` still answer one change at a time, when a step has more than one. Steps that come after you started don't change the map until you press `s`.

### Sending a review to GitHub (`review-pull-request`)

When the project's `origin` is on GitHub, finishing a review offers to open a pull request with what you accepted. The question shows the repository, the new branch, every file and the title:

- `y` — Send it: Ruvi makes the branch (`ruvi/<title>`), the commit and the push, and opens GitHub's page with the pull request filled in. Create it there
- `e` — Edit its title and description first, as one text: the first line is the title. `:w` goes back to the question with your text, `:q!` without it. Works before you read to the end. If it is open already, you go to it. `:reviewtitle` changes only the title
- `f` — Write the changes to your files instead
- `r` — Keep reviewing

**Your files and your branch stay as they are.** The code is in the pull request, and `git pull` brings it after the merge. The commit starts from the newest code of the default branch and holds only what you accepted.

The code leaves with the push, before the pull request exists. If the repository runs checks on every push, they run it then.

The commit is signed when your Git signs (`commit.gpgsign`), and the push uses your own login. When the project sets your name or address (`user.name`, `user.email`), the question shows them. Ruvi asks for no password, so unlock your SSH key first with `ssh-add`. The project's own Git hooks don't run.

**A later review of the same chat** can go to the same pull request, when its plugin supports it. The question then says `Adds to:` with the branch, and shows only what is new. If that pull request was merged, a new one starts. Such a review can't be written to your files, because they don't have the first part.

**When the pull request doesn't fit on the default branch any more,** its chat can solve it, when the plugin supports it. Run `git pull` and ask in the chat to join both. The review then starts from your file, so it shows what the pull request changes in the newest code. The question adds `Brings the newest code of main into that branch`: the commit joins the two, as `git merge` does, and GitHub can merge the pull request again. Files that nobody changed twice are joined without a review.

The plugin can write the title and the description, and the question shows both whole. GitHub's page has them filled in, where a very long description is cut. When the review changed after you edited them, the question says so.

**Without a click on GitHub** (`open-pull-request`): with one plugin that has `"pull-requests"` in its `allow`, such as [ruvi-github](https://github.com/Rue0612/ruvi-github), that plugin opens the pull request after your yes, once the code is there. The question then says `Opened by:` with its name. The message at the end has the number and the address.

- The plugin gets the repository, the branches, the commit's name, the title and the description. It never gets the code, and it can't push.
- Before a later review of the same chat, Ruvi asks it how the earlier pull request stands. After a merge a new one starts from the newest code. After a close without a merge a new one starts too, with the changes of the closed one in it. The question says which.
- If it isn't signed in, fails, or takes over 30 seconds, GitHub's page opens filled in, and the message says why. Nothing is lost: the code is there already. If it can't say how the earlier one stands within 10 seconds, Ruvi takes it as open, unless its code is merged.
- With two such plugins Ruvi uses neither, and says so. Take `"pull-requests"` out of one.

When newer code on GitHub was in a file that you reviewed, Ruvi joins your change to it, and the message names the file: read it again on GitHub. After a close without a merge, it also names the files on the new branch that others changed.

If something fails, nothing is sent, the message says why, and the review stays open to try again. That happens when:

- the change doesn't fit on the newest code, such as two reviews of the same lines
- another file of the pull request doesn't fit either, and the review leaves it out
- somebody else changed, on the branch, a file that the review solves
- the branch of the pull request was deleted or replaced before it was merged
- a file is only on your own branch, or Git ignores it
- a file goes through a Git filter, such as Git LFS or one that encrypts: commit it yourself
- the project's own Git configuration chooses the key or a program for signing, or one for the login: move that setting to yours with `git config --global`
- it takes more than three minutes

If the connection ends during the push, the message says that the code may have arrived, and names the branch to look for.

Ruvi offers no pull request when its own files are in the project, as when you open your home folder, because plugins could read them there.

`review_pull_request = false` turns this off (`:help options`). `browser` is the command that opens the page.

### Just make the pull request (`direct-pull-request`)

With `direct_pull_requests = ["ruvi-harness"]` in `config.toml`, a plugin can ask to send its work to GitHub before you read it. It is off for every plugin until you name it. Ruvi then asks one question, when you stop typing, with the repository, the branch, every file, which of them are deleted, and the title:

- `y` — Send all of it, as it is in the review
- `r` — Read it first: goes to the review, which ends as any other. The question starts here
- `<Esc>` — Close the question. The review waits in its tab

**You read the code on GitHub, before you merge.** Until then nobody has. It leaves with your yes: GitHub's checks can run it at once, with what they have access to, and in a public repository anyone can see it.

**Some reviews always have to be read,** and then a message says why:

- a file of it can run without you calling it, or is deleted and could: CI jobs, `build.rs`, `Cargo.toml`, procedural macros, `.cargo/`, Git hooks, and the settings and orders of AI agents
- it solves a conflict of its pull request
- it has a `.gitattributes`, which chooses what GitHub shows
- it goes on a pull request that changes a `Cargo.toml` or a `.gitattributes`
- you changed its text, which its plugin didn't check
- a `Cargo.toml` of the project can't be read, or is larger than 256 KiB
- it can't become a pull request, or a file of it changed on disk

Each review is asked about once, and not when you answered a change of it. If the sending fails, the review stays open with no answers, and nothing counts as accepted.

### The list of pull requests (`pull-requests`)

`:github pulls` lists the open pull requests of the project's repository on GitHub, the last changed first, and `<CR>` reads one on a map (`:help read-pull-request`). It needs the plugin [ruvi-github](https://github.com/Rue0612/ruvi-github), with `"pull-requests"` in its `allow`. The project's `origin` says which repository.

- `j` / `k`, `gg` / `G` — Next and previous, first and last. The wheel moves too
- `<CR>` — Read it: Ruvi gets its code and compares it with the branch it goes into, so you don't type the base. A click only selects
- `o` — Open its page in your browser
- `<Tab>` / `<S-Tab>` — Next and previous filter: `Ready`, `Drafts`, `Bots` (opened by a program) and `All`
- `r` — Ask GitHub again. The list never does it by itself
- `q` — Close the list

Each one shows its number and title, who opened it and into which branch, when it last changed, and how much of it you read since Ruvi opened: `✓` looks good, `✗` needs a change, `·` waits. `explained` says that its author explains it, and in how many steps (`:help pull-request-explanations`). After new commits it says so. A branch that is not the default one is in the color of a warning.

The keys are in `[keymaps.pull_requests]`, with the actions `pull_requests.next`, `prev`, `first`, `last`, `review`, `open_page`, `refresh`, `next_filter`, `prev_filter` and `close`.

**For this list the plugin only reads.** It learns the name of the repository, and gives titles, texts and branches. It writes only when you say yes to a comment (`:help read-pull-request`) or to a pull request of your own (`:help open-pull-request`). Ruvi gets the code from GitHub by itself, only from that repository, and no plugin sees it. The list works without a sign-in when the repository is public. It shows 100 at most, and says when there are more.

### Reading a pull request (`read-pull-request`)

`:pullrequest 426` gets pull request 426 from GitHub and shows it on a map in its own tab: each file it changes, grouped by folder, or its author's explanation (below). The project's `origin` says which repository. The code is compared with the default branch. When the pull request goes into another branch, type it too: `:pullrequest 426 dev`.

- `<CR>` on the first box — Start: shows the first file that waits. On another box, shows that file
- `y` — It looks good. Goes to the next file that waits, once the whole change was on the screen
- `n` — It needs a change: asks why, and goes to the next
- `s` — With an explanation: switch between its steps and the files by folder. The same file stays open, and your answers stay. `review_map` in `config.toml` says which comes first
- `q` — Back to the map, and from there closes the pull request
- `<leader>hf` — Show your notes: how many files look good, which need a change and why. It opens by itself after the last file. Copy the notes, open the pull request in your browser, or send the notes to GitHub as one comment
- `<leader>hq` — Close the pull request

**You only read.** `y` and `n` approve nothing on GitHub, and nothing is merged or sent without you. None of your files change. Your answers are only in memory. While Ruvi is open, the same command brings them back, and after new commits only the files that changed ask again.

**Your notes can go to GitHub as one comment,** when the plugin [ruvi-github](https://github.com/Rue0612/ruvi-github) is there and signed in. `Send the notes to GitHub…` first shows all of the comment and where it goes, and nothing is sent before you say yes. It has your notes, each with its file and line, how much you did not read, and the commit you read. It is only a comment: it never approves the pull request or asks for changes. Everyone who can see the pull request can read it, and the plugin gets its text. Ruvi doesn't offer the same notes twice while it is open. If no answer comes, look at the page on GitHub before you send them again.

**Nothing in it runs.** Ruvi gets the code into a temporary repository of its own, which it deletes at once: your folder, your branches and your `.git` stay as they are. It runs no hook, filter or build, and no language server or plugin gets the code. Files that run without you calling them, such as build scripts and CI jobs, are marked `▲ can run`, their box says when, and the `Risks` filter shows only those. What the lines don't show is said in words: a link, a submodule, a file that is no text, a file that can now be run as a program.

**With an explanation** (`:help pull-request-explanations`), the map follows the code instead, when you open it from the list (`:help pull-requests`), which brings the text. On the left, under `When`, are the moments something happens, such as a key you press. On the right, under `Then`, are the steps that follow, in the order the code runs, and the selected one shows its text. `h` and `l` go between the two sides. `y` and `n` answer a whole step. A step has the mark of its files: `▲ can run` or `✗` when one of them has it, and `✓` when all of them do.

- `If …` — Another way leaves here. Its steps are to the right, or the line says at which step it goes on
- `◂ Also happens when …` — Another moment arrives at the same step
- `▸ Goes on with …` — The next step is in the list of another moment
- `▲ Goes back to step …` — It goes back to an earlier step
- `┆ Ruvi didn't find this link in the code` — The name that should link the two steps is not in the code of both. Read this part with care

`In the author's words:` comes before what the author wrote, and `Checked by Ruvi:` before what Ruvi found by itself. The changes that no step explains are in `Not explained`, so an explanation can't hide one. If it can't be read, the first box says why, and the files are grouped by folder.

Ruvi uses no login for this, so a private repository can't be read yet. It gives up after a minute, and on a pull request of more than 500 files. A file of more than 1 MiB is named but not shown, and so is what comes after the first 32 MiB.

### Explaining a pull request (`pull-request-explanations`)

Whoever opens a pull request, usually an agent, can explain it for the map with one fenced block in its text, best inside a closed `<details>`. After the three backticks comes `ruvi-review`, then the JSON:

```json
{
  "version": 1,
  "commit": "<full hash of the newest commit>",
  "paths": [{ "start": "You press x", "steps": ["key", "off", "ask"] }],
  "tests": ["tests"],
  "steps": [
    {
      "id": "key", "title": "Ruvi sees that you pressed x", "text": "It only counts on the map, so typing an x in a file still works.",
      "code": [{ "path": "src/keys.rs", "lines": [10, 24] }],
      "next": [
        { "to": "ask", "name": "ask_server" },
        { "to": "off", "name": "clear", "if": "hints are off" }
      ]
    },
    { "id": "off", "title": "The old hint goes away", "code": [{ "path": "src/view.rs" }] },
    { "id": "ask", "title": "Ruvi asks the server for hints", "code": [{ "path": "src/ask.rs" }] },
    { "id": "tests", "title": "Tests", "code": [{ "path": "tests/keys.rs" }] }
  ]
}
```

- `paths` — Each one starts where something happens and lists its steps in the order the code runs. List each step once: a path that joins another ends with a `next` to the step where they join
- `next` — Where a step leads. The first is the main way, and the others are branches, with `if` saying when. Put the steps of a branch in the path too, right after the step where it leaves. `name` is a name that the code of both steps has: Ruvi looks it up
- `code` — The files of a step. `lines` are the first and the last line in the new file, `old` the same in the old one, for lines that go. Without them, it is the whole file
- `moved`, `tests` — Steps that only move code, and tests and help
- `other` — `[{ "title", "steps" }]`, for changes with no path, such as a rename

**Write it as you would tell a colleague** who never saw this code. Before you open the pull request, read `When <start>, then <title>, <title>…` aloud: it should sound like a person talking.

- A title is a short, full sentence that says who does what: you, Ruvi, the server. Tell what is seen or what happens, not which part of the code does it
- A `start` completes "When …": `You pick a pull request`
- A `text` says why, in one or two everyday sentences. Names from the code belong in `name`, and only there
- An `if` completes "If …": `something is wrong`

| Don't write | Write |
| --- | --- |
| `Take the text of the list` | `Ruvi finds the author's explanation` |
| `Check it with the code` | `Ruvi checks it against the real code` |
| `Lay out the columns` | `Each step gets its place on the map` |
| `A stranger wrote it: fixed limits, and one wrong thing refuses all of it.` | `Anyone can write one, so Ruvi is careful. If any part is wrong, it ignores the whole explanation.` |

A title has 40 characters at most, a text 400, an `if` 24 and a `name` 80. There are at most 64 steps, 256 places in the code, 8 links from a step and 16 paths and groups. Ruvi shows it only as text, and never does what it says.

### Code in the map tab (`map-code`)

`<CR>` on a node with code shows its whole file full screen, with the changes marked and the node's explanation in a note above its own lines. It opens at the first change that does more than take a name from another file (`use`, `import`). The bar below says whether you are browsing or editing.

- **Browsing:** the code is read-only, and the map's keys still work. Moving to another node shows its code. `zj` / `zk` scroll, `zz` goes back to the change, and `zo` or `gg` show the map again.
- **Editing:** `<leader>htm` or `m` switches to the proposal itself, with Vim's keys, and back. The review's tab shows the same text. A deleted file shows its old text, with nothing to edit.
- **Vim's `m` (set mark)** doesn't work in the map tab. To get it back, set `m = false` in `[keymaps.map]` and `[keymaps.map_edit]`.

### Minimap (`map-minimap`)

Over that code, the bottom-right corner shows a small map with the current node selected and its place in the order (`2/5`). It takes up to a third of the window each way.

- `<leader>hto` switches between this level and the whole map. So does `o` while browsing; while editing, `o` opens a line.
- It goes while it would cover code.
- `default_minimap` picks the first one. `max_minimaps = 2` shows both inside a group, and `0` shows none.

The chat of an agent on a plugin's map shows the same minimap, with the same key and options. It goes while it would cover text, so nothing you read or allow is hidden.
