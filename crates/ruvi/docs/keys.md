# Key Reference

Every default key by mode. `<leader>` is Space. Any key here can be changed or disabled (`:help config`, Keymaps). `:help keymaps` lists the keys in effect now.

## Normal mode

- `<leader>sf` / `<leader>sg` — Find files / text (`:help picker`)
- `<leader>sw` — Find the word under the cursor (`:help picker`)
- `<leader>sh` / `<leader>sk` / `<leader>sc` — Find help / keys / commands (`:help picker`)
- `<leader>sr` — Find files in Ruvi's config folder (`:help picker`)
- `<leader>s.` — Recent files (`:help picker`)
- `<leader><leader>` — Open tabs (`:help picker`)
- `\` — File tree (`:help file_tree`)
- `<leader>q` — Diagnostics in the location list (`:help lsp`)
- `<leader>f` — Format, also in Visual mode (`:help lsp`)
- `<leader>k` — Keep this tab (`:help preview-tab`)
- `<leader>uw` — Toggle line wrap
- `<leader>tt` — Open a terminal here (`:help external_terminal`)
- `<leader>z` / `<leader>Z` / `<leader>O` — Toggle fold / close all / open all (`:help folds`)
- `zc` / `zo` / `za` / `zR` / `zM` — Close / open / toggle fold, open all, close all
- `<leader>hp` — List what waits for you in the chats (`:help keys`, Chat tab)
- `K` — Documentation (`:help lsp`)
- `grd` / `gd` / `grD` / `grt` / `gri` / `grr` — Definition / definition / declaration / type / implementation / references (`:help lsp`)
- `grn` — Rename the symbol (`:help lsp`)
- `<leader>uh` — Toggle inlay hints (`:help lsp`)
- `gra` — Code actions, also in Visual mode (`:help lsp`)
- `]d` / `[d` — Next / previous diagnostic (`:help lsp`)
- `<C-w>d` — Diagnostics of this line (`:help lsp`)
- `]c` / `[c` — Next / previous Git change, or diff hunk in a diff (`:help git-signs`)
- `<leader>gs` / `<leader>gr` / `<leader>gp` — Stage / reset / preview a Git change; the first two also in Visual mode (`:help git-signs`)
- `<leader>gS` / `<leader>gR` / `<leader>gu` — Stage / reset every change of the file, undo the last stage
- `<Esc>` — Clear the search highlight
- `/` / `?` / `n` / `N` / `*` / `#` — Search (`:help search`)
- `:` — Command line (`:help ex`)
- `<C-Left>` / `<C-Down>` / `<C-Up>` / `<C-Right>` — Window on that side
- `<S-Tab>` — Last window used, in any tab (`:help window-switch`)
- `<C-w>c` / `<C-w>q` / `<C-w>o` — Close, only (`:help splits`)
- `<C-w>s` / `<C-w>v` — Only say the file is already open: there are no splits (`:help window-placement`)
- `<C-w>w` / `<C-w>W` / `<C-w>h` / `<C-w>j` / `<C-w>k` / `<C-w>l` — Move between windows
- `<C-w>=` / `<C-w><` / `<C-w>>` / `<C-w>+` / `<C-w>-` — Resize windows
- `gt` / `gT` — Next / previous tab
- `u` / `<C-r>` / `.` — Undo / redo / repeat
- `q{reg}` / `@{reg}` / `@@` — Record / replay a macro
- `p` / `P` — Paste after / before
- `sa` / `sd` / `sr` — Surround: add / delete / replace (`:help surround`)
- `zz` / `zt` / `zb` — Put the line at the center / top / bottom
- `<C-d>` / `<C-u>` / `<C-f>` / `<C-b>` — Scroll half / a full page
- `<C-e>` / `<C-y>` — Scroll one line down / up
- `<C-z>` — Suspend Ruvi

More: `:help motions`, `:help editing`.

## Insert mode

- `<Esc>` / `<C-[>` — Normal mode
- `<BS>` / `<CR>` — Delete back (one `shiftwidth` in the indent) / new line with indent
- `<Tab>` / `<C-y>` — Accept the completion (menu open)
- `<Tab>` — Indent to the next stop (menu closed): `shiftwidth` before the text, `tabstop` after it
- `<C-n>` / `<C-p>` / `<Down>` / `<Up>` — Next / previous completion (menu open)
- `<C-e>` — Hide the menu until you type
- `<C-space>` — Open the menu
- `<C-k>` — Signature of the call you are typing; again closes it (`:help lsp`)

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

A message that doesn't fit wraps over the rows above:

- `<CR>` / `<Esc>` / `<C-c>` — Close
- Any other key, `<leader>` too — Close and run the key

One taller than the screen shows pages, with `-- More --`:

- `<Space>` / `f` / `<PageDown>` / `<C-f>` — Next page
- `b` / `<PageUp>` / `<C-b>` — Previous page
- `j` / `<CR>` / `<Down>` — Line down; `k` / `<Up>` — line up
- `d` / `u` — Half a page down / up
- `g` / `G` — First / last page
- `q` / `<Esc>` / `<C-c>` — Close; `:` — close and open the command line

Theme key: `more_msg_fg`.

## Lists

- `<CR>` — Go to the entry under the cursor

## Key hints

After `<leader>`, a panel shows the next keys (`:help which-key`). Groups: `<leader>s` Search, `<leader>t` Terminal, `<leader>o` Opencode, `<leader>a` Antigravity, `<leader>u` UI toggle, `<leader>g` Git, `<leader>h` Harness, `gr` LSP.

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
- `<leader>hf` — Finish. In a project on GitHub, offers to open a pull request with what you accepted (`:help review-pull-request`). Otherwise applies it to your files. Asks first, naming the files, when one can run without you calling it: build scripts, macros and settings, git hooks, editor and AI agent settings, CI jobs. Also asks when files go to the trash, and names them. Every file you accepted changes in is saved, also the ones you have open. If one has unsaved changes of yours, they are saved too, and the question names the file first. Undo takes the change back in the file you have open: save to write that. Nothing is applied when a file changed on disk or is read-only
  - If a file with accepted changes is no longer what the review showed (changed, deleted, created, or now behind a link), nothing is applied and the review stays open. Reject that file to apply the rest
  - A deleted file also stays when it has unsaved changes, when Git ignores it (so has no copy of it), or when it can't be shown whole (binary or too large)
- A plugin can update an open review when your files change, such as after you accept another one. Your answers stay on the changes that are still the same, and so do your edits. Any other change waits for you again
- `<leader>hq` — Quit, applying nothing; closing a window does the same

## Chat tab (`harness-chat`)

A plugin's chat has its own tab, drawn by Ruvi. Your messages, reviews, questions and permission asks are panels; the agent's text is plain; tools and turn ends start with a mark. The chat follows new blocks until you move. Sending a message goes back to the end, so the chat follows the answer. Keys are in `[keymaps.chat]`. The mouse wheel scrolls, a click selects a message (on a review it also opens it), and a click in the text box writes there.

There are three modes, named in the statusline: **Normal** moves over messages, **Insert** writes in the text box, and **Visual** has messages marked, which your next message replies to.

| Key | Does |
| :--- | :--- |
| `i`, `a`, `I`, `A` | Write a message (Insert); `<Esc>` leaves the box |
| `v`, `V`, `<C-v>` | Mark or unmark the message (Visual) |
| `<Esc>` | Unmark all and clear the search highlight |
| `<CR>` | Open the message: its review, file or question |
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

**Questions in the chat:** a plugin's question can show its answers under it, each with its key. It takes no key while you write or while another message is selected. Go to it (`<Esc>` leaves the text box), then:

- An answer's letter picks it, unless `[keymaps.chat]` uses that key. `y` says yes (`[keymaps.dialog]`, `:help config`): on the selected question it wins over copying, and a started copy (`"+`, `3`, Visual mode) keeps its `y`. Numbers pick nothing.
- `<CR>` starts choosing: `j` and `k` move, `<CR>` picks and `<Esc>` goes back.
- A click on an answer picks it.

You can answer once the whole question was on the screen for `question_delay` (`:help options`).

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
- `<Tab>` / `<S-Tab>` — Next / previous filter
- `m` — Same as `<leader>htm`
- `o` — Same as `<leader>hto`

Each box has its title and a line that says what changed, in the theme's color for that kind of change; a group counts what it holds. The selected box grows to show its explanation. When some boxes don't fit the screen, the map shows the part around the selected one, and each side says how many it hides (`▾ 4 more`).

Click a box or filter to select it. Drag an empty space to move the view with the mouse, also past the edges of the map; zooming or opening another map frames it again. On a map bigger than the screen, moving by the keys keeps the selected box in the middle, and the view stops at the map's edges. A move that isn't a drag glides there, and on a map of cards a card that moves to another place glides to it, with the lines drawn once it arrives (`map_smooth_scroll`, `:help options`). Closing the tab ends the walkthrough.

### A map of cards (`map-cards`)

Some plugins send a map with a project in the middle and its cards around it, such as the agents of `ruvi-harness`. It uses the same keys, with these differences:

- `<CR>` — Open the card. A project, a team or a goal can open its own map. The first line then shows the way to it, and a card there can open a map you came through
- `a` — Everything the card can do, each line with its key. `j` `k` `<CR>` or a click pick one, `<Esc>` closes
- An action that asks for text opens a box beside the card: `<CR>` sends it, `<Esc>` cancels, and it edits like the text box of a chat
- `-`, `gg`, or moving past the edge — Back to all projects
- `-` on the outer map — Close a map that was opened from another one (the last line then shows `- out`)
- `zo` / `zi` — See the map from afar, with narrower cards that say less, or close again. Only on a map that plugins divide into inner maps
- `m` — Go to the chat of that plugin you were in last (`m` in a chat comes back to the map)
- `q` — Close the map

A card can have keys of its own. The last line shows every key that works on the selected card, or only `a` when they don't fit. Filters do nothing here. When cards are off the screen, each side says how many (`3 more ▸`).

### Reviewing on the map (`map-review`)

Each node of a review's map asks about its own changes. The bar at the bottom shows how many you accepted (`✓`) and rejected (`✗`) and how many wait (`·`), with the keys.

- `<CR>` on the first box — Start: shows the code of the first change that waits
- `y` — Accept what this node is about, and go to the next node that waits
- `n` — Reject it; asks for a reason, as `<leader>hrh` does, and goes to the next
- After the last answer, Ruvi asks whether to open a pull request or change your files. `<leader>hf` finishes earlier and `<leader>hq` quits, applying nothing

`y` counts only once the whole change was on the screen, for `question_delay` (`:help options`). If part of it is further down, `y` scrolls there instead, and you answer when you have read it. When the text of a change is different from what you read, you have to see it again.

Changes that the plugin's map doesn't explain are in the group `Not on the map`, which Ruvi makes itself. When two nodes are about the same change, it is accepted after a yes on both.

### Sending a review to GitHub (`review-pull-request`)

When the project's `origin` is on GitHub, finishing a review offers to open a pull request with what you accepted. The question shows the repository, the new branch, every file and the title:

- `y` — Send it: Ruvi makes the branch (`ruvi/<title>`), the commit and the push, and opens GitHub's page with the pull request filled in. Create it there
- `e` — Change its title first (`:reviewtitle`)
- `f` — Write the changes to your files instead
- `r` — Keep reviewing

**Your files and your branch stay as they are.** The code is in the pull request, and `git pull` brings it after the merge. The commit starts from the newest code of the default branch and holds only what you accepted.

The code leaves with the push, before the pull request exists. If the repository runs checks on every push, they run it then.

The commit is signed when your Git signs (`commit.gpgsign`), and the push uses your own login. When the project sets your name or address (`user.name`, `user.email`), the question shows them. Ruvi asks for no password, so unlock your SSH key first with `ssh-add`. The project's own Git hooks don't run.

**A later review of the same chat** can go to the same pull request, when its plugin supports it. The question then says `Adds to:` with the branch, and shows only what is new. If that pull request was merged, a new one starts. Such a review can't be written to your files, because they don't have the first part.

The plugin can write the title and the description. Read them on GitHub's page before you create the pull request. A very long description is cut there. When newer code on GitHub was in a file that you reviewed, Ruvi joins your change to it, and the message names the file: read it again on GitHub.

If something fails, nothing is sent, the message says why, and the review stays open to try again. That happens when:

- the change doesn't fit on the newest code, such as two reviews of the same lines
- the branch of the pull request was deleted or replaced before it was merged
- a file is only on your own branch, or Git ignores it
- a file goes through a Git filter, such as Git LFS or one that encrypts: commit it yourself
- the project's own Git configuration chooses the key or a program for signing, or one for the login: move that setting to yours with `git config --global`
- it takes more than three minutes

If the connection ends during the push, the message says that the code may have arrived, and names the branch to look for.

Ruvi offers no pull request when its own files are in the project, as when you open your home folder, because plugins could read them there.

`review_pull_request = false` turns this off (`:help options`). `browser` is the command that opens the page.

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

**The plugin only lists.** It learns the name of the repository, and gives titles, texts and branches. Ruvi gets the code from GitHub by itself, only from that repository, and no plugin sees it. The list works without a sign-in when the repository is public. It shows 100 at most, and says when there are more.

### Reading a pull request (`read-pull-request`)

`:pullrequest 426` gets pull request 426 from GitHub and shows it on a map in its own tab: each file it changes, grouped by folder, or its author's explanation (below). The project's `origin` says which repository. The code is compared with the default branch. When the pull request goes into another branch, type it too: `:pullrequest 426 dev`.

- `<CR>` on the first box — Start: shows the first file that waits. On another box, shows that file
- `y` — It looks good. Goes to the next file that waits, once the whole change was on the screen
- `n` — It needs a change: asks why, and goes to the next
- `q` — Back to the map, and from there closes the pull request
- `<leader>hf` — Show your notes: how many files look good, which need a change and why. It opens by itself after the last file. Copy the notes, or open the pull request in your browser
- `<leader>hq` — Close the pull request

**You only read.** `y` and `n` approve nothing on GitHub: Ruvi sends nothing, merges nothing and changes none of your files. Your answers are only in memory. While Ruvi is open, the same command brings them back, and after new commits only the files that changed ask again.

**Nothing in it runs.** Ruvi gets the code into a temporary repository of its own, which it deletes at once: your folder, your branches and your `.git` stay as they are. It runs no hook, filter or build, and no language server or plugin gets the code. Files that run without you calling them, such as build scripts and CI jobs, have a red mark that says when, and the `Risks` filter shows only those. What the lines don't show is said in words: a link, a submodule, a file that is no text, a file that can now be run as a program.

**With an explanation** (`:help pull-request-explanations`), the map follows the code instead, when you open it from the list (`:help pull-requests`), which brings the text. Each path starts where something happens, such as a key you press, and beside the selected one are its steps in the order the code runs. `y` and `n` then answer a whole step.

- `▼` — The step leads to the one below, and the words say how. `also when …` names another path that arrives there
- `├` — Another way leaves here. Its steps are one level to the right, up to `ends here` or the step where it goes on
- `▲` — It goes back to an earlier step
- `┆` — The name that should link the two steps is not in the code of both. Read this part with care

`The pull request says:` comes before the author's words, and `Checked by Ruvi:` before what Ruvi found by itself. The changes that no step explains are in `Not on the map`, so an explanation can't hide one. If it can't be read, the first box says why, and the files are grouped by folder.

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
      "id": "key", "title": "Read the key", "text": "Why it is so.",
      "code": [{ "path": "src/keys.rs", "lines": [10, 24] }],
      "next": [
        { "to": "ask", "how": "calls", "name": "ask_server" },
        { "to": "off", "how": "calls", "name": "clear", "if": "turned off" }
      ]
    },
    { "id": "off", "title": "Clear it", "code": [{ "path": "src/view.rs" }] },
    { "id": "ask", "title": "Ask the server", "code": [{ "path": "src/ask.rs" }] },
    { "id": "tests", "title": "Tests", "code": [{ "path": "tests/keys.rs" }] }
  ]
}
```

- `paths` — Each one starts where something happens and lists its steps in the order the code runs. List each step once: a path that joins another ends with a `next` to the step where they join
- `next` — Where a step leads. The first is the main way, and the others are branches, with `if` saying when. Put the steps of a branch in the path too, right after the step where it leaves. `name` is a name that the code of both steps has: Ruvi looks it up
- `code` — The files of a step. `lines` are the first and the last line in the new file, `old` the same in the old one, for lines that go. Without them, it is the whole file
- `moved`, `tests` — Steps that only move code, and tests and help
- `other` — `[{ "title", "steps" }]`, for changes with no path, such as a rename

A title has 26 characters at most, a text 400, the words of a link 24 and its name 80. There are at most 64 steps, 256 places in the code, 8 links from a step and 16 paths and groups. Ruvi shows it only as text, and never does what it says.

### Code in the map tab (`map-code`)

`<CR>` on a node with code shows its file full screen, with the changes marked and the node's explanation in a note above its own lines. The bar below says whether you are browsing or editing.

- **Browsing:** the code is read-only, and the map's keys still work. Moving to another node shows its code. `zj` / `zk` scroll, `zz` goes back to the change, and `zo` or `gg` show the map again.
- **Editing:** `<leader>htm` or `m` switches to the proposal itself, with Vim's keys, and back. The review's tab shows the same text. A deleted file shows its old text, with nothing to edit.
- **Vim's `m` (set mark)** doesn't work in the map tab. To get it back, set `m = false` in `[keymaps.map]` and `[keymaps.map_edit]`.

### Minimap (`map-minimap`)

Over that code, the bottom-right corner shows a small map with the current node selected and its place in the order (`2/5`). It takes up to a third of the window each way.

- `<leader>hto` switches between this level and the whole map. So does `o` while browsing; while editing, `o` opens a line.
- It goes while it would cover code.
- `default_minimap` picks the first one. `max_minimaps = 2` shows both inside a group, and `0` shows none.

The chat of an agent on a plugin's map shows the same minimap, with the same key and options. It goes while it would cover text, so nothing you read or allow is hidden.
