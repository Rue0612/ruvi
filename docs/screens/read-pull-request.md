# Reading a pull request

`:pullrequest {number} [base]`, or a card of the [list](list-pull-requests.md), shows a pull request from GitHub on the map of a [review](review.md). This page says only what is different there. Keys and limits: `:help read-pull-request`. Pictures: default theme, 100×28 cells, with real pull requests.

## What it is for

To read what a pull request changes, and to note what is wrong with it. **It is only read:** nothing is approved or merged, and your files stay as they are. The notes go to GitHub only after a yes of their own.

## States

### 1. Getting it

A message says that Ruvi is asking GitHub, and you go on working. If you moved to another tab or are typing when it arrives, it waits in its own tab and a message says so. If it can't be read, the message says why.

### 2. Map

The first box has the title of the pull request when it was opened from the [list](list-pull-requests.md), or the subject of its first commit, then how much changes and the base. A base that is not the default branch is in the color of a warning, and a sentence says so. Then come the folders, and a box for each file: new, changed or removed, with its lines. Ruvi makes this map, with nothing from the author but the names.

![Map by folder](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/1-map.png)

A file that can run by itself has Ruvi's mark `▲ can run` until it has an answer, as in a review ([0130](../decisions/0130-ruvi-marks-the-changes-of-a-review.md)). The selected box says when it runs:

![Files that run by themselves](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/2-risks.png)

### 3. Map of an explained one

When the text of the pull request has an explanation, the map has two columns. On the left, under "When", are the moments something happens. On the right, under "Then", is what happens next, one step per row, in order. Only the selected step shows its text, so the rest stays short. The first moment is selected when the map opens.

![The steps of one moment](https://raw.githubusercontent.com/Rue0612/ruvi-media/93e63af51a073258e8263fad53d2bf6f0fc874a3/ruvi/explain-pull-request/2027-01-when-then/1-steps.png)

Over the columns, the map says where the pull request goes and whether any file in it runs on its own, both in the color of a warning when they need care. Under "The other changes" are the changes that belong to no moment, and `Not explained`, for the files that nobody explained. Each row on the left counts the steps you answered, with `▲` while one of them can run.

Words between two steps say what the order alone doesn't. In the color of a warning: "If …", where the path splits, and "Ruvi didn't find this link in the code", after a dashed line. In gray: "Also happens when …", where another moment arrives at the same step, and "Goes on with …", where the path goes on in another one. The box of a branch is beside its words, or under them without room.

![A moment that joins another](https://raw.githubusercontent.com/Rue0612/ruvi-media/93e63af51a073258e8263fad53d2bf6f0fc874a3/ruvi/explain-pull-request/2027-01-when-then/2-second-start.png)

"About this pull request" has what the author says about all of it, then what Ruvi checked, each after a line that says whose it is:

![About the pull request](https://raw.githubusercontent.com/Rue0612/ruvi-media/93e63af51a073258e8263fad53d2bf6f0fc874a3/ruvi/explain-pull-request/2027-01-when-then/3-about.png)

The whole file shows, with a note over the step's code, in paragraphs with room between them: which place of the step it is, what Ruvi found that needs care, the author's words, and the steps before and after. It opens at the first change that does more than take a name from another file:

![One step](https://raw.githubusercontent.com/Rue0612/ruvi-media/05595f938f7e17dde63ef6ae01378d738e4a60e5/ruvi/explain-pull-request/2027-01-step-card/after.png)

On the map, a step has Ruvi's mark at the end of its row, for all of its places: `▲ can run` or `✗ needs a change` when one of them has it, and `✓ looks good` only when all of them do. Without room, an answer shows only its sign, but `▲ can run` always has its words:

![Answered steps](https://raw.githubusercontent.com/Rue0612/ruvi-media/93e63af51a073258e8263fad53d2bf6f0fc874a3/ruvi/explain-pull-request/2027-01-when-then/5-answered.png)

`s` shows the files by folder instead, as without an explanation, and `s` again the steps. The same file stays selected or open, and the answers stay. The bar says what the key does:

![Steps, then folders, then steps, on the map and over the code](https://raw.githubusercontent.com/Rue0612/ruvi-media/f84cfac74d3d9e2a1a3dbffe69da7d290623621e/ruvi/explain-pull-request/2027-01-look-switch/switch.gif)

### 4. One file

As one change of a review, but the bar says `reading`, and `y` and `n` say "looks good" and "needs a change". The statusline names the pull request and its base before the path. What the lines don't show, such as a file that can now be run, is in the note.

![One file](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/3-code.png)

Back on the map, each file says what you think of it: `✓ looks good` or `✗ needs a change`. These are not the words of a review, and no title is crossed out.

![Answered files on the map](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/5-answered.png)

### 5. The end

After the last file or step, or on `review.finish`: how many look good, need a change or were not read, then the notes, each with its place. You can copy them, open the page on GitHub, or keep reading.

![The notes at the end](https://raw.githubusercontent.com/Rue0612/ruvi-media/76c215e02db179a6a1ba494cf1d0962aeac67de9/ruvi/read-pull-request/2027-01/4-end.png)

With a plugin that sends comments, such as ruvi-github, the first answer is `Send the notes to GitHub…`, and the last line says that nothing goes before you see all of it. Once they were sent, it says so and doesn't offer the same notes again.

![The notes, with a way to send them](https://raw.githubusercontent.com/Rue0612/ruvi-media/9f885597721b46bf1c8c81f295ca2fbbf8e35871/ruvi/read-pull-request/2027-01-comment/1-notes.png)

### 6. The comment

Where it goes, which plugin sends it, and the whole comment as the author gets it. The list scrolls when it is long. It starts on `Back to your notes`, so a second `<CR>` by habit sends nothing. After the yes, a message has the address of the comment, or says why it may not be there.

![The comment, before it is sent](https://raw.githubusercontent.com/Rue0612/ruvi-media/9f885597721b46bf1c8c81f295ca2fbbf8e35871/ruvi/read-pull-request/2027-01-comment/2-question.png)

### 7. Again

The same command brings the answers back while Ruvi is open. After new commits, only the files that changed wait again.

## Actions

Names are for `[keymaps]`. The map's own keys are those of a review.

| Action | Default key | Here |
| --- | --- | --- |
| `review.accept_hunk`, `review.reject_hunk` | `y`, `n` | Looks good; needs a change: a file, or a whole step |
| `review.finish` | `<leader>hf` | Shows the notes |
| `review.quit` | `<leader>hq` | Closes it, and keeps the answers |
| `map.back` | `q` | From the code to the map, and from there closes it |
| `review.toggle_view` | `s`, or `<leader>htv` | Switches between the steps and the files by folder (`review_map` says which comes first) |
| `review.toggle_map` | `<leader>htm` or `m` | Refused: there is nothing to edit |

## Colors

Those of a review. On the boxes:

| On screen | Theme key |
| --- | --- |
| Bar of a new file, `✓ looks good` | `plugin_ok_fg` |
| Bar of a changed file, a base that is not the default one, `▲ can run` | `plugin_warn_fg` |
| Bar of a removed file, `✗ needs a change` | `plugin_error_fg` |
| Counts, most words between steps | `plugin_muted_fg` |
| "If …", a link that Ruvi did not find, `Not explained` | `plugin_warn_fg` |

## Idea or terminal

**Keep in any front end:**

- The base is always on the screen.
- The words are not those of a review: a yes here approves nothing.
- The end says that nothing is merged or written, and what is sent.
- The whole comment shows before the yes, which is never the answer it starts on.
- A comment is never an approval, and there is no key that approves or merges on GitHub.
- The author's words and what Ruvi found are never in one sentence, and each says whose it is.
- Files that no step explains always show.
- There is no way to write or send the code, and no plugin or language server gets it. The plugin that sends the comment gets its text.
- Invisible characters in names show as their codes.

**Only because of the terminal:** what [review.md](review.md) lists.

## Choices

| Decided | Record |
| --- | --- |
| Read on the review's map, without a login, and only read | [0090](../decisions/0090-read-a-pull-request-on-the-map.md) |
| Explanations follow the path of the code | [0093](../decisions/0093-explanations-follow-the-path-of-the-code.md) |
| The notes go as one comment, never an approval | [0162](../decisions/0162-the-notes-go-to-github-as-one-comment.md) |
| Answer on the map with `y` and `n` | [0061](../decisions/0061-a-review-is-answered-on-its-map.md) |
