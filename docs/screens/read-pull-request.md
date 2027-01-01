# Reading a pull request

`:pullrequest {number} [base]`, or a card of the [list](list-pull-requests.md), shows a pull request from GitHub on the map of a [review](review.md). This page says only what is different there. Keys and limits: `:help read-pull-request`. Pictures: default theme, 100×28 cells, with real pull requests.

## What it is for

To read what a pull request changes, and to note what is wrong with it. **It is only read:** nothing is approved, merged, sent or written.

## States

### 1. Getting it

A message says that Ruvi is asking GitHub, and you go on working. If you moved to another tab or are typing when it arrives, it waits in its own tab and a message says so. If it can't be read, the message says why.

### 2. Map

The first box has the title of the pull request when it was opened from the [list](list-pull-requests.md), or the subject of its first commit, then how much changes and the base. A base that is not the default branch is in the color of a warning, and a sentence says so. Then come the folders, and a box for each file: new, changed or removed, with its lines. Ruvi makes this map, with nothing from the author but the names.

![Map by folder](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/1-map.png)

A file that can run by itself has Ruvi's mark `▲ can run` until it has an answer, as in a review ([0130](../decisions/0130-ruvi-marks-the-changes-of-a-review.md)). The selected box says when it runs:

![Files that run by themselves](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/2-risks.png)

### 3. Map of an explained one

When the text of the pull request has an explanation, the map has three columns: the first box, the paths, and the steps of the selected path. The first box has what the author says, then what Ruvi checked, each after a line that says whose it is. A path says how many steps it has and where it goes on. `Not on the map`, always last, has the files that no step explains.

![Paths and steps](https://raw.githubusercontent.com/Rue0612/ruvi-media/009bbd2e5cfaac51fd8abf9246aa278fa0b0c360/ruvi/explain-pull-request/2027-01/2-split-and-join.png)

Between two steps, `▼` and words say how one leads to the next. Where the path splits, `├` says when, and the branch is one level to the right. Where another path joins, the line says `also when …`. A dashed line, `┆`, is a link that Ruvi did not find in the code. A second path has only its own steps, then the step where it joins the first:

![A path that joins another](https://raw.githubusercontent.com/Rue0612/ruvi-media/009bbd2e5cfaac51fd8abf9246aa278fa0b0c360/ruvi/explain-pull-request/2027-01/3-second-path.png)

The note over the code of a step says where it comes from, the author's words, where it goes on, and what Ruvi found:

![One step](https://raw.githubusercontent.com/Rue0612/ruvi-media/009bbd2e5cfaac51fd8abf9246aa278fa0b0c360/ruvi/explain-pull-request/2027-01/4-one-step.png)

On the map, a step has Ruvi's mark for all of its places: `▲ can run` or `✗ needs a change` when one of them has it, and `✓ looks good` only when all of them do. The author's words give it room, and the number of files stays:

![Answered steps](https://raw.githubusercontent.com/Rue0612/ruvi-media/009bbd2e5cfaac51fd8abf9246aa278fa0b0c360/ruvi/explain-pull-request/2027-01/5-answered-steps.png)

### 4. One file

As one change of a review, but the bar says `reading`, and `y` and `n` say "looks good" and "needs a change". The statusline names the pull request and its base before the path. What the lines don't show, such as a file that can now be run, is in the note.

![One file](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/3-code.png)

Back on the map, each file says what you think of it: `✓ looks good` or `✗ needs a change`. These are not the words of a review, and no title is crossed out.

![Answered files on the map](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/5-answered.png)

### 5. The end

After the last file or step, or on `review.finish`: how many look good, need a change or were not read, then the notes, each with its place. You can copy them, open the page on GitHub, or keep reading.

![The notes at the end](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/4-end.png)

### 6. Again

The same command brings the answers back while Ruvi is open. After new commits, only the files that changed wait again.

## Actions

Names are for `[keymaps]`. The map's own keys are those of a review.

| Action | Default key | Here |
| --- | --- | --- |
| `review.accept_hunk`, `review.reject_hunk` | `y`, `n` | Looks good; needs a change: a file, or a whole step |
| `review.finish` | `<leader>hf` | Shows the notes |
| `review.quit` | `<leader>hq` | Closes it, and keeps the answers |
| `map.back` | `q` | From the code to the map, and from there closes it |
| `review.toggle_map` | `<leader>htm` or `m` | Refused: there is nothing to edit |

## Colors

Those of a review. On the boxes:

| On screen | Theme key |
| --- | --- |
| Bar of a new file, `✓ looks good` | `plugin_ok_fg` |
| Bar of a changed file, a base that is not the default one, `▲ can run` | `plugin_warn_fg` |
| Bar of a removed file, `✗ needs a change` | `plugin_error_fg` |
| Counts, words between steps | `plugin_muted_fg` |

## Idea or terminal

**Keep in any front end:**

- The base is always on the screen.
- The words are not those of a review: a yes here approves nothing.
- The end says that nothing is sent, merged or written.
- The author's words and what Ruvi found are never in one sentence, and each says whose it is.
- Files that no step explains always show.
- There is no way to write or send the code, and no plugin or language server gets it.
- Invisible characters in names show as their codes.

**Only because of the terminal:** what [review.md](review.md) lists.

## Choices

| Decided | Record |
| --- | --- |
| Read on the review's map, without a login, and only read | [0090](../decisions/0090-read-a-pull-request-on-the-map.md) |
| Explanations follow the path of the code | [0093](../decisions/0093-explanations-follow-the-path-of-the-code.md) |
| Answer on the map with `y` and `n` | [0061](../decisions/0061-a-review-is-answered-on-its-map.md) |

## Not built yet

- Sending the notes as a comment (`T8.25`).
