# 0161. A plugin opens the pull request

Accepted, 2026-12-28 (Rue). Adds to [0122](./0122-an-accepted-review-becomes-a-pull-request.md) and [0092](./0092-a-plugin-lists-and-ruvi-draws-pull-requests.md).

**Decision:** after the user's yes and the push, Ruvi asks the plugin with `pull-requests` to open the pull request, and shows its number and address. No click is left on GitHub.
- **Only Ruvi starts it.** A plugin can't ask for a pull request, and no two plugins talk to each other. Ruvi sends `pull-request/open`, and then tells the plugin of the review the number, with `review/pull-request`.
- **The plugin gets no code:** the repository, the two branches, the commit's name, the title and the text. Ruvi keeps the commit and the push, and holds no sign-in to GitHub.
- **The question shows all of it.** It says who opens the pull request, and has the whole description: there is no page any more where the user reads it first. One longer than GitHub takes is cut before the question, and says so. It is on a page inside the question, with a background and a bar of its own, so none of its rows looks like one of Ruvi's. There it reads as it will on GitHub: it keeps its empty lines, a run of them as one, and the marks of headings, items and code are a weight, a bullet and a color. Every other mark stays as it is written: a link shows where it goes, and a comment that GitHub hides is there to read. When backticks don't pair on their own line, or there is a block of code, all marks stay.
- **Ruvi makes the address** from the repository and the number, so a plugin can't send the user to another page.
- **GitHub's page stays the other way:** without such a plugin, and when it fails or takes over 30 seconds. The code is there by then. With two such plugins Ruvi uses neither.
- **How an earlier pull request stands is asked before the question** (`pull-request/state`), and for that the user waits 10 seconds at most. It is asked each time they finish the review. The question opens only if they are still in that review. Without an answer, 0122 counts.
- **After a merge, a new one starts from the newest code.** Ruvi alone can miss it, when the same lines changed again since.
- **After a close without a merge, a new one starts from the last commit that Ruvi sent there.** So it has the earlier changes too, and the question says so. What others pushed after that commit is not in it. What they pushed before is, and the message after the push names each file that isn't as the user accepted it.

**Why:** the sign-in and the network stay in the plugin's sandbox, and the user's key and the code stay out of it. This ends a limit of 0122, where a closed pull request looked open.

**Limits:**
- A plugin that lies can give the number of another pull request of the same repository, or say that an open one is closed. Then a new branch starts, and the question shows it.
- When the answer comes late, the pull request can be open already. GitHub's page then leads to it.
- The text of an open pull request isn't changed by a later review: the user may have edited it.
- If Ruvi closes before the answer, nobody hears the number. The next review of the chat finds the pull request again.

**Rejected:**
- Start from the default branch after a close: the earlier part would be missing, without a word, in a pull request that needs it.
- Go on with a closed one: nobody looks at it.
- Tell every plugin that a branch was pushed: nobody would answer for the pull request, so Ruvi couldn't know whether to open the page.
- A message between plugins: one could then ask for pull requests without the user.
- Show the description only as a hint: the user would publish a text that they never saw.
