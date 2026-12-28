# Review

Ruvi draws the review. A plugin sends the changes and the map; with [`ruvi-harness`](https://github.com/Rue0612/ruvi-harness), one opens at the end of each turn of an agent that changed files. Pictures: Ruvi at `454a991`, default theme, 100×28 cells, with a scripted test agent.

## What it is for

To understand what an agent changed and say yes or no to it. **Your files change only when you finish.**

A review has three places:

| Place | What it shows |
| --- | --- |
| Map tab | The changes as a tree, in reading order. This is where a review starts |
| Code in the map tab | One change, full screen, with its explanation on it. This is where you answer |
| Review tab | The files as a diff, side by side or inline, which you can edit |

## States

### 1. Ready

The review opens in tabs behind the one you're in, so it never takes your typing. A message and the `N pending` count say it waits. The harness's card in the chat says how many files, and whether the agent is still explaining or what the explanation cost.

![Chat with the review card](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/01-chat-card.png)

### 2. Map

A tree from left to right: the whole change, its groups, then each change. A box has a title and one line that says what kind of change it is, with warnings (`can run`, `no test`). Only the selected box grows, to show the explanation. Text from the agent comes first and says whose it is; facts that were checked follow under `Checked, not from the agent`. Sides with hidden boxes say how many (`▾ 2 more`). On top: filters. At the bottom: the node, accepted `✓`, rejected `✗`, waiting `·`, and the next key.

![Map](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/02-map.png)

The group `Not on the map` is made by Ruvi, for changes that the plugin's map leaves out. They need an answer too.

Zoomed all the way out, only titles stay:

![Whole map](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/03-whole-map.png)

### 3. One change

The whole file, with the changes marked and the note above its own lines. The corner map marks where you are and the place in the order (`2/14`). The bar says `browsing` (read-only) or `editing`.

![Code of a change](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/04-change.png)

A change in a file that can run by itself has a red bar on its note, and the note says when it runs:

![A build script](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/05-file-that-runs.png)

### 4. More to read

A yes counts only for code that was drawn on the screen. If part of the change is further down, `y` scrolls there and says so.

![Scrolled, asking to read on](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/06-more-to-read.png)

### 5. Rejecting

A reason is asked first, on the command line. A blank one rejects nothing.

![Asking for the reason](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/07-reject-reason.png)

### 6. Review tab

A step card over the code explains the current node; `n` and `p` step, `m` shows the map, `q` closes.

![Step card](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/08-step-card.png)

The bar says which file and change, whether it is accepted, rejected or pending, the totals and the view.

![Side by side](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/09-side-by-side.png)

![Inline](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/10-inline.png)

### 7. Finish

After the last answer, or on `review.finish`, Ruvi may ask a question before it writes. In a project on GitHub it offers a pull request, and shows all that would leave the computer: where it goes, the branch, every file, what stays out, and the title last, because others may have written it. It starts on `Keep reviewing`.

![The question at the end](https://raw.githubusercontent.com/Rue0612/ruvi-media/d206ef2a09436e9a9a9d455e6a4c466b9d8c72e1/ruvi/review-to-pull-request/1-question.png)

Sent, a message names the branch, and your files are as they were:

![After sending](https://raw.githubusercontent.com/Rue0612/ruvi-media/d206ef2a09436e9a9a9d455e6a4c466b9d8c72e1/ruvi/review-to-pull-request/2-sent.png)

If it can't be sent, nothing is, and the review stays open with the reason:

![The review stays open](https://raw.githubusercontent.com/Rue0612/ruvi-media/d206ef2a09436e9a9a9d455e6a4c466b9d8c72e1/ruvi/review-to-pull-request/3-refused.png)

A later review from the same chat goes to the same pull request, and the question says so:

![The question of a second review](https://raw.githubusercontent.com/Rue0612/ruvi-media/d206ef2a09436e9a9a9d455e6a4c466b9d8c72e1/ruvi/review-to-pull-request/4-same.png)

Then the review's tabs close, and the chat keeps what happened:

![Ended review](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/11-ended.png)

### 8. Narrow window

At 70 cells the map keeps the selected box and says what is hidden to the side (`10 more ▸`). The bars drop words and cut titles before they drop the counts or keys.

![Narrow map](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/12-narrow-map.png)

![Narrow code](https://raw.githubusercontent.com/Rue0612/ruvi-media/211c7876df01317f6045c2a3e5c8916aed5a1846/ruvi/screens-review/13-narrow-code.png)

### When something is wrong

Not pictured; see `:help plugin-review`.

- A file changed on disk, was deleted or created, or became a link: nothing is applied, and the review stays open.
- A file is read-only: nothing is applied.
- A conflict, a binary file or a very large one isn't in the review. The harness lists it, to copy from the worktree.
- Your files changed while the review was open: the plugin can update it. Answers stay on changes that are the same; the others wait again.

## Actions

Names are for `[keymaps]`; `:help keymaps` lists the keys in effect.

| Where | Action | Default key |
| --- | --- | --- |
| Code in the map tab, map | `review.accept_hunk`, `review.reject_hunk` | `y`, `n` |
| Review tab | `review.accept_hunk`, `review.reject_hunk` | `<leader>hah`, `<leader>hrh` |
| Review tab | `review.accept_file`, `review.reject_file` | `<leader>haf`, `<leader>hrf` |
| Review | `review.finish`, `review.quit` | `<leader>hf`, `<leader>hq` |
| Review tab | `review.toggle_view` | `<leader>htv` |
| Review, map | `review.toggle_map`, `review.toggle_overview` | `<leader>htm` or `m`, `<leader>hto` or `o` |
| Map | `map.select_left`, `_down`, `_up`, `_right` | `h` `j` `k` `l`, arrows |
| Map | `map.pan_left`, `_down`, `_up`, `_right` | `zh` `zj` `zk` `zl`, Shift + arrows |
| Map | `map.zoom_in`, `map.zoom_out`, `map.whole`, `map.frame` | `zi`, `zo`, `gg`, `zz` |
| Map | `map.next_node`, `map.prev_node` | `]n`, `[n` |
| Map | `map.enter`, `map.up`, `map.back` | `<CR>`, `-`, `q` |
| Map | `map.next_filter`, `map.prev_filter` | `<Tab>`, `<S-Tab>` |

The mouse selects a box, filters, and drags the map.

Options (`:help options`): `textwidth`, `default_minimap`, `max_minimaps`, `map_smooth_scroll`, `map_smooth_scroll_duration`, `question_delay`, `review_pull_request`. The harness has `explain_reviews`.

## Colors

| On screen | Theme key |
| --- | --- |
| Map: box, selected box, its line and title | `map_node_bg`, `map_selected_bg`, `map_selected_fg` |
| Map: groups, links | `map_group_fg`, `map_link_fg` |
| Selection mark `❯` | `dialog_key_fg` |
| Explanation-only and dimmed boxes, separators, hints | `plugin_muted_fg` |
| Accepted; rejected or risk; pending or editing; browsing | `plugin_ok_fg`, `plugin_error_fg`, `plugin_warn_fg`, `plugin_info_fg` |
| `Review:` and `Map:` | `plugin_accent_fg` |
| Bars | `statusline_fg`, `statusline_bg` |
| Step card | `float_bg`, `float_fg`, `float_border_fg`, `float_title_fg` |
| Diff | `diff_add_bg`, `diff_delete_bg`, `diff_change_bg`, `diff_text_bg`, `diff_filler_bg` |

## Idea or terminal

**Keep in any front end:**

- The map is the review, and it opens first, for any size.
- The explanation sits on the code it explains, not beside the map.
- One answer per node, and only for code that was shown, for long enough to be read.
- Ruvi, not the plugin, decides what is asked and draws the code. Plugins send pointers.
- The agent's words are marked as the agent's, apart from what was checked.
- Color is never the only sign: kinds have words, and diff lines have `+`, `-` or `~`.
- A node keeps its place: the layout is the same every time, so you find things by position.
- Nothing is written until you finish, and a review never takes your typing.

**Only because of the terminal:**

- Cells: titles cut with `…`, `▾ N more` at the sides.
- Keys first: every action has a key, and the bars teach them. A graphical version needs buttons too, but keeps the keys.
- Box lines and arrows drawn with characters.
- The reason asked on the command line. A text box near the change would do.
- Zoom in steps (two lines, titles, groups). A graphical map can zoom smoothly, as long as the same things drop in the same order.

## Choices

| Decided | Record |
| --- | --- |
| Map and code views, keys, layout, minimap | [0031](../decisions/0031-review-code-and-map-views.md) |
| Answer on the map with `y` and `n` | [0061](../decisions/0061-a-review-is-answered-on-its-map.md) |
| Ask before applying files that run | [0038](../decisions/0038-ask-before-applying-what-runs.md) |
| Never overwrite a changed file; never change Git's files | [0039](../decisions/0039-a-review-never-overwrites-a-changed-file.md), [0040](../decisions/0040-a-review-never-changes-git-files.md) |
| Open behind; follow your files | [0047](../decisions/0047-reviews-open-behind.md), [0050](../decisions/0050-an-open-review-follows-your-files.md) |
| Save open files too | [0063](../decisions/0063-a-review-saves-open-files-too.md) |
| Accepted code can go to a pull request, and only there | [0086](../decisions/0086-an-accepted-review-becomes-a-pull-request.md) |
| Deleted files | [0029](../decisions/0029-review-file-deletion.md) |
| The agent explains the review | [harness 0068](https://github.com/Rue0612/ruvi-harness/blob/main/docs/decisions/0068-the-agent-explains-its-review.md) |

Each record lists what was rejected and why. The one that shapes the screen most: **code is not kept beside the map** (0031).

## Not built yet

0031 also describes these, which the screens above don't have:

- A column with a numbered `◆` per node beside the code, a margin with comments, and a footer with keys.
- `<leader>htc` to toggle comments.
