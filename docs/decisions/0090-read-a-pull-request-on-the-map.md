# 0090. A pull request is read on the review's map

Accepted, 2026-12-28

**Decision:** `:pullrequest {number} [base]` gets a pull request of the project's repository from GitHub and shows it on the map of decision 0031, with the keys of 0061. It can only be read.
- **Ruvi gets the code itself.** It fetches `refs/pull/{number}/head` and the base from the `origin` of the project, into a temporary repository of its own that it deletes at once (0122). The project's `.git` is not used, and no login is sent.
- **The code is a stranger's, so nothing runs.** No checkout, hook, filter, text converter or submodule, and no setting of the project's Git. No language server and no plugin gets it, `editor/text` included: an agent could take what is written there for orders.
- **There is no way to write or send it.** The review is Ruvi's own and marked read-only, so its end is only a list of notes. Its files are under a path that is no folder (`github.com/…/pull/426`).
- **`y` and `n` are the reader's notes.** They approve nothing on GitHub. A yes still needs the code to have been on the screen.
- **Answers stay in memory only.** They come back when the pull request is opened again, on the changes that still do the same (0050).
- **What a diff hides is said in words:** links, submodules, files that are no text, line ends, and files that can now be run. A file that runs by itself has the mark of 0038, also when only a manifest makes it run, from any folder of its code.
- **The base is always on the screen.** Without a login Ruvi can't ask GitHub for it, so it takes the default branch, or the one that the user types, and says when it is not the default one.
- **Without explanations, the map groups the files by folder.** Ruvi draws it, with no AI.
- **Limits:** a minute, 500 files, 1 MiB for a file and 32 MiB in all.

**Why:** agents in the cloud open more pull requests than a person can read well on GitHub's page, and the review's map is where they already read the work of local agents.

**Rejected:**
- Check it out in a worktree: it writes to the project's `.git`, and hooks, filters and language servers reach the code.
- Approve or merge from Ruvi: the user does that on GitHub, so nothing in Ruvi, and no agent, ever can.
- Let the plugin that lists pull requests bring the code: Ruvi would show what a plugin says is on GitHub.
- Ask GitHub's API for the title and the base without a login: few requests an hour are allowed, and the list will bring both.
- Keep the answers on disk: a history of what the user reads.
