# 0093. A pull request is explained along the path of its code

Accepted, 2026-12-29

**Decision:** whoever opens a pull request, usually an agent, can write an explanation of it in its text. Ruvi shows it on the map of decision 0090, in the order in which the code runs.
- **In the text of the pull request,** as one fenced `ruvi-review` block of JSON, with a version. It has steps with a title, a text, and the places in the code, never the code itself. The format is in `:help pull-request-explanations`.
- **A path starts where something happens,** such as a key or an option, and ends where the user sees the result. After the paths come code that moved, other subjects, tests and help.
- **It is written as one person tells another:** each step is a short, full sentence about who does what, without names from the code. The guidance for authors, with good and bad examples, is in `:help pull-request-explanations`.
- **The map reads as a sentence:** "When" something happens, on the left, "Then" these steps, on the right. Only the selected step shows its text.
- **A path splits and joins.** Each step is on the map once. The first `next` of a step is the main way, below it. Another one starts with "If …" and goes to the right, or says at which step it goes on. Where a second path arrives, a line says so.
- **Its author is a stranger, so an explanation is only text.** It opens nothing, runs nothing and answers nothing. Invisible characters show as their codes, and what is too long is cut.
- **What the author says and what Ruvi found never mix.** Each has a line that says whose it is. Without room for both, the author's words are cut.
- **Ruvi checks, with no AI:**
  - each place is one that the pull request changes;
  - the name of each link is a whole word in the code of both steps, or the link is dashed and says that Ruvi didn't find it;
  - which files changed after the explanation was written.
- **It can't hide a change.** What no step has goes to `Not explained`, which only Ruvi can make. A step with a file that runs by itself has Ruvi's mark `▲ can run` until it has an answer.
- **`y` and `n` answer a step,** all of its changes together, once they were on the screen. A change in two steps has one answer.
- **The files by folder are one key away** (`s`, 2027-01-01): a reader may want the whole of each file, not the story. The answers are about the changes, so they are the same in both, and `review_map` says which comes first.
- **A block that can't be read is not used at all.** The first box says why, and the map groups the files by folder.
- **Limits:** 64 steps, 256 places, 8 links from a step, 16 paths, and 512 KiB of each step's code to look a name up in.

**Why:** a person understands a change more easily when it is told in the order it happens. The agent that wrote the code already knows that order. Ruvi's part takes no AI, and gives the code to nobody.

**Cost:** for the author only. The explanation of the pull request of decision 0090 (56 files, 15 steps) takes 5,306 characters.

**Limit:** a found name says that both steps have it, not that one really calls the other. The words are the author's.

**Rejected:**
- Three columns with the text of every step (the first version): too much to read at once, and the order was hard to see.
- Let an agent of the user explain it on opening: it reads all the code again each time, guesses the reasons, and would take orders written there.
- Find the paths from the code alone: it needs an index for each language, and still doesn't say why.
- A file in the repository: it would be merged with the code.
- Draw a branch of a branch: it gets a path of its own, so a path stays one column that is read downwards.
