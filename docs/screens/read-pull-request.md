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

### 3. One file

As one change of a review, but the bar says `reading`, and `y` and `n` say "looks good" and "needs a change". The statusline names the pull request and its base before the path. What the lines don't show, such as a file that can now be run, is in the note.

![One file](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/3-code.png)

Back on the map, each file says what you think of it: `✓ looks good` or `✗ needs a change`. These are not the words of a review, and no title is crossed out.

![Answered files on the map](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/5-answered.png)

### 4. The end

After the last file, or on `review.finish`: how many files look good, need a change or were not read, then the notes, each with its place. You can copy them, open the page on GitHub, or keep reading.

![The notes at the end](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/4-end.png)

### 5. Again

The same command brings the answers back while Ruvi is open. After new commits, only the files that changed wait again.

## Actions

Names are for `[keymaps]`. The map's own keys are those of a review.

| Action | Default key | Here |
| --- | --- | --- |
| `review.accept_hunk`, `review.reject_hunk` | `y`, `n` | Looks good; needs a change |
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
| Counts | `plugin_muted_fg` |

## Idea or terminal

**Keep in any front end:**

- The base is always on the screen.
- The words are not those of a review: a yes here approves nothing.
- The end says that nothing is sent, merged or written.
- There is no way to write or send the code, and no plugin or language server gets it.
- Invisible characters in names show as their codes.

**Only because of the terminal:** what [review.md](review.md) lists.

## Choices

| Decided | Record |
| --- | --- |
| Read on the review's map, without a login, and only read | [0090](../decisions/0090-read-a-pull-request-on-the-map.md) |
| Answer on the map with `y` and `n` | [0061](../decisions/0061-a-review-is-answered-on-its-map.md) |

## Not built yet

- Explanations along the path of the code (`T8.25`).
- Sending the notes as a comment (`T8.25`).
