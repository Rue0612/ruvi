# Review

Ruvi draws the review. A plugin sends the changes and the map; with [`ruvi-harness`](https://github.com/Rue0612/ruvi-harness), one opens at the end of each turn of an agent that changed files. Pictures: Ruvi at `454a991`, the map and the build script at `37258946`, the `catppuccin-mocha` theme, 100×28 cells, with a scripted test agent.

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

![Chat with the review card](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/01-chat-card.png)

### 2. Map

A tree from left to right: the whole change, its groups, then each change. A box has a title and one line that says what kind of change it is, with warnings such as `no test`, then Ruvi's own mark ([0130](../decisions/0130-ruvi-marks-the-changes-of-a-review.md)): `▲ can run` while it has no answer and its file can run by itself, `✓ accepted`, or `✗ rejected` with the title crossed out. Only the selected box grows, to show the explanation. Text from the agent comes first and says whose it is; facts that were checked follow under `Checked, not from the agent`. Sides with hidden boxes say how many (`▾ 2 more`). On top: filters. At the bottom: the node, accepted `✓`, rejected `✗`, waiting `·`, and the next key.

![Map](https://raw.githubusercontent.com/Rue0612/ruvi-media/077048f60f40bdf508e5e16ab51b2ac3cfef2ede/ruvi/review-keys/map.png)

A plugin can add actions for the whole map ([0111](../decisions/0111-a-plugin-can-act-on-a-whole-map.md)). They are at the end of the bar and in the right-click menu, and their keys work from any box. The harness has one, `t` for "Test the tests"; its words in the bar change while it runs:

![Map with an action of its own](https://raw.githubusercontent.com/Rue0612/ruvi-media/855653172ae051621ca469c806d5de3dcceafc54/ruvi/map-actions-2/map-running.png)

![The action in the right-click menu](https://raw.githubusercontent.com/Rue0612/ruvi-media/855653172ae051621ca469c806d5de3dcceafc54/ruvi/map-actions-2/map-menu.png)

The group `Not on the map` is made by Ruvi, for changes that the plugin's map leaves out. They need an answer too.

Zoomed all the way out, only titles stay, each with the sign of its mark. A closed group has `▲` while one of its changes can run and waits:

![Whole map](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/03-whole-map.png)

A plugin can also tell the changes as steps ([0160](../decisions/0160-a-plugin-tells-the-steps-of-its-review.md)), and then the map starts with them: "When" something happens, on the left, "Then" what follows, on the right. Only the selected step shows its text. Above them, Ruvi says that nothing changes until the review is finished, and how many files can run on their own. Each step keeps its warnings and Ruvi's marks:

![Map in steps](https://raw.githubusercontent.com/Rue0612/ruvi-media/d9a5dd0a499ca16f9a9e2bfd03f86df26752e684/ruvi/review-steps/2-steps.png)

`s` shows the groups instead, and `s` again the steps. The same change stays selected, and it answers nothing. What no step has is under `Not explained`, which Ruvi makes itself:

![Changes that no step has](https://raw.githubusercontent.com/Rue0612/ruvi-media/d9a5dd0a499ca16f9a9e2bfd03f86df26752e684/ruvi/review-steps/5-not-explained.png)

### 3. One change

The whole file, with the changes marked and the note above its own lines. The corner map marks where you are and the place in the order (`2/14`). The bar says `browsing` (read-only) or `editing`.

![Code of a change](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/04-change.png)

A change in a file that can run by itself has a red bar on its note, and the note says when it runs:

![A build script](https://raw.githubusercontent.com/Rue0612/ruvi-media/077048f60f40bdf508e5e16ab51b2ac3cfef2ede/ruvi/review-keys/build-script.png)

### 4. More to read

A yes counts only for code that was drawn on the screen. If part of the change is further down, `y` scrolls there and says so.

![Scrolled, asking to read on](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/06-more-to-read.png)

### 5. Rejecting

A reason is asked first, on the command line. A blank one rejects nothing.

![Asking for the reason](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/07-reject-reason.png)

### 6. Review tab

A step card over the code explains the current node, in the box every window uses ([0099](../decisions/0099-one-look-for-every-box.md)): the walkthrough's title, which step this is and the plugin that shows it, then the kind (`Explain`, `Risk`, `Question`, `Tip`) and the node. The bar has the color of the kind. The code behind keeps its colors, since the card doesn't take the keyboard. Its last row has the keys: those of the node's actions, `n` and `p` step, `m` shows the map, `q` closes. An action that asks for text opens a field in the card, and then the keys are `Enter` and `Esc`.

![Step card](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/08-step-card.png)

The bar says which file and change, whether it is accepted, rejected or pending, the totals and the view.

![Side by side](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/09-side-by-side.png)

![Inline](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/10-inline.png)

### 7. Finish

After the last answer, or on `review.finish`, Ruvi may ask a question before it writes. In a project on GitHub it offers a pull request, and shows all that would leave the computer: where it goes, the branch, every file, and last a card with the text that GitHub will show, apart from Ruvi's own, because others may have written it. Each answer says what it does. It starts on `Keep reviewing`.

![The question at the end](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/browser.png)

Sent, a message names the branch, and your files are as they were:

![After sending](https://raw.githubusercontent.com/Rue0612/ruvi-media/0a57d855f3bb46a979b6b5a5af2f69c32a5c783a/ruvi/review-to-pull-request-2/2-sent.png)

If it can't be sent, nothing is, and the review stays open with the reason:

![The review stays open](https://raw.githubusercontent.com/Rue0612/ruvi-media/0a57d855f3bb46a979b6b5a5af2f69c32a5c783a/ruvi/review-to-pull-request-2/3-refused.png)

With a plugin that opens pull requests, such as ruvi-github, the question names it and shows the whole description, because you don't pass by GitHub's page ([0161](../decisions/0161-a-plugin-opens-the-pull-request.md)):

![The question with a plugin that opens the pull request](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/start.png)

`e` opens the title and the description as one text, with Ruvi's own keys and a box that says how to go back ([0164](../decisions/0164-the-user-edits-the-text-of-a-pull-request.md)):

![Editing the title and the description](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/editing.png)

`:w` goes back to the question, which starts over with the new text. At its end, the answers work:

![The end of the question, after editing](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/end.png)

After your yes, the message has the number and the address:

![The pull request is open](https://raw.githubusercontent.com/Rue0612/ruvi-media/eda5a9d54f09558b2e82d3886763fc62c2b6aa99/ruvi/plugin-opens-pull-request/2-opened.png)

When the plugin can't open it, the message says why, and GitHub's page opens filled in:

![Nobody is signed in](https://raw.githubusercontent.com/Rue0612/ruvi-media/eda5a9d54f09558b2e82d3886763fc62c2b6aa99/ruvi/plugin-opens-pull-request/5-signed-out.png)

A later review from the same chat goes to the same pull request, and the question says so:

![The question of a second review](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/same.png)

When the earlier pull request was closed or merged, the plugin knows, and the question says that this is a new one:

![The earlier pull request was closed](https://raw.githubusercontent.com/Rue0612/ruvi-media/67d42e390c3bcd77ac85043de79d221727eb54b7/ruvi/question-guide/earlier-closed.png)

When that review solves a conflict with the default branch, the question says that its newest code comes into the branch too:

![The question of a review that solves a conflict](https://raw.githubusercontent.com/Rue0612/ruvi-media/510c67d6d1520aa45e47808bc6605e437d439a20/ruvi-harness/chat-solves-conflict/2-question.png)

A plugin you named in `direct_pull_requests` can ask to send a review before you read it ([0155](../decisions/0155-a-pull-request-before-you-read-it.md)). The question comes by itself, in front of what you were doing, and starts on `Read it first`, which shows the review:

![The question before reading](https://raw.githubusercontent.com/Rue0612/ruvi-media/325a889e7ee6aecff53816cd8750606b648464d5/ruvi/direct-pull-request/1-question.png)

Files that the change deletes have a list of their own there, under `Deletes 1 file:`.

When a file can run by itself, a message says which, and the review waits in its tab:

![A review that has to be read](https://raw.githubusercontent.com/Rue0612/ruvi-media/325a889e7ee6aecff53816cd8750606b648464d5/ruvi/direct-pull-request/2-has-to-be-read.png)

Then the review's tabs close, and the chat keeps what happened:

![Ended review](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/11-ended.png)

While a change has no answer, `review.finish` always asks, and says how many have none:

![Question with one change not answered](https://raw.githubusercontent.com/Rue0612/ruvi-media/1754cd2a126e295a55394aeebd73d3baf6007f4c/ruvi/finish-asks/one-not-answered.png)

### 8. Narrow window

At 70 cells the map keeps the selected box and says what is hidden to the side (`10 more ▸`). The bars drop words and cut titles before they drop the counts or keys.

![Narrow map](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/12-narrow-map.png)

![Narrow code](https://raw.githubusercontent.com/Rue0612/ruvi-media/99377dc91d2f2c15f80c779e0884d18b57d363c3/ruvi/screens-review-framed-2/13-narrow-code.png)

### 9. A list of texts

A plugin can ask about texts and not code, such as notes that an agent wrote ([0118](../decisions/0118-a-review-can-be-a-list-of-texts.md)). There is no map and no diff: one window with plain text, which you edit as any text. A rule over each one has its heading, and says at its end `not kept yet`, `✓ kept` or `✗ left out`. The first line of a text is its title, in bold. The keys are at the bottom, with what they do now for the text under the cursor.

![Two notes, one kept and one being changed](https://raw.githubusercontent.com/Rue0612/ruvi-media/94279b93725039265c3d3f852115123f84f1d3ae/ruvi/list-of-texts/notes.png)

![A note left out](https://raw.githubusercontent.com/Rue0612/ruvi-media/94279b93725039265c3d3f852115123f84f1d3ae/ruvi/list-of-texts/left-out.png)

Leaving one out asks for no reason. A text you change after your answer waits for one again. `review.finish` ends it with those you kept, and the others stay unanswered.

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
| Map with steps | `review.toggle_view` | `s`, or `<leader>htv` |
| Review, map | `review.toggle_map`, `review.toggle_overview` | `<leader>htm` or `m`, `<leader>hto` or `o` |
| Map | `map.select_left`, `_down`, `_up`, `_right` | `h` `j` `k` `l`, arrows |
| Map | `map.pan_left`, `_down`, `_up`, `_right` | `zh` `zj` `zk` `zl`, Shift + arrows |
| Map | `map.zoom_in`, `map.zoom_out`, `map.whole`, `map.frame` | `zi`, `zo`, `gg`, `zz` |
| Map | `map.next_node`, `map.prev_node` | `]n`, `[n` |
| Map | `map.enter`, `map.up`, `map.back` | `<CR>`, `-`, `q` |
| Map | `map.next_filter`, `map.prev_filter` | `<Tab>`, `<S-Tab>` |
| Map | A plugin's action for the whole map | The plugin asks for it; a key of `[keymaps.map]` wins |

The mouse selects a box, filters, and drags the map.

Options (`:help options`): `textwidth`, `default_minimap`, `max_minimaps`, `map_smooth_scroll`, `map_smooth_scroll_duration`, `question_delay`, `review_pull_request`, `direct_pull_requests`. The harness has `explain_reviews`.

## Colors

| On screen | Theme key |
| --- | --- |
| Map: box, selected box, its line and title | `map_node_bg`, `map_selected_bg`, `map_selected_fg` |
| Map: groups, links | `map_group_fg`, `map_link_fg` |
| Explanation-only and dimmed boxes, separators, hints | `plugin_muted_fg` |
| Accepted; rejected or risk; pending or editing; browsing | `plugin_ok_fg`, `plugin_error_fg`, `plugin_warn_fg`, `plugin_info_fg` |
| `Review:` and `Map:` | `plugin_accent_fg` |
| Bars; their keys | `statusline_fg`, `statusline_bg`; `plugin_key_fg` |
| Step card | `dialog_bg`, or `float_bg` mixed with `fg`, `float_fg`, `dialog_key_fg`, `plugin_muted_fg`; its field `float_bg` |
| Step card: bar and kind | `plugin_info_fg`, `plugin_error_fg`, `plugin_warn_fg`, `plugin_ok_fg` |
| List of texts: rule and `not kept yet`; heading; title | `plugin_muted_fg`; `fg`; `fg`, bold |
| Diff | `diff_add_bg`, `diff_delete_bg`, `diff_change_bg`, `diff_text_bg`, `diff_filler_bg` |

A theme with `map_blocks = true` draws the boxes of the map as flat blocks, as on [the board](board.md#colors) ([0129](../decisions/0129-a-strong-color-on-a-map-needs-you.md)): the color of a box is in its bar and in the words that say what kind of change it is, gray once it is answered. What warns is bold, and the selected box is one block in `map_selected_bg` and `map_selected_fg`.

A change that can run and has no answer yet is one block in `map_waiting_bg`, after a gap beside its bar; the answers are blocks in `map_accepted_bg` and `map_rejected_bg`.

![The map as blocks](https://raw.githubusercontent.com/Rue0612/ruvi-media/595f83a911b8b6aa1001b9e166ca5d3ccc6c6e36/ruvi/waiting-gap/review-map.png)

![Closed groups](https://raw.githubusercontent.com/Rue0612/ruvi-media/595f83a911b8b6aa1001b9e166ca5d3ccc6c6e36/ruvi/waiting-gap/closed-groups.png)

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
| Accepted code can go to a pull request, and only there | [0122](../decisions/0122-an-accepted-review-becomes-a-pull-request.md) |
| A plugin opens that pull request | [0161](../decisions/0161-a-plugin-opens-the-pull-request.md) |
| A review can be a list of texts | [0118](../decisions/0118-a-review-can-be-a-list-of-texts.md) |
| Deleted files | [0029](../decisions/0029-review-file-deletion.md) |
| The agent explains the review | [harness 0068](https://github.com/Rue0612/ruvi-harness/blob/main/docs/decisions/0068-the-agent-explains-its-review.md) |

Each record lists what was rejected and why. The one that shapes the screen most: **code is not kept beside the map** (0031).

## Not built yet

0031 also describes these, which the screens above don't have:

- A column with a numbered `◆` per node beside the code, a margin with comments, and a footer with keys.
- `<leader>htc` to toggle comments.
