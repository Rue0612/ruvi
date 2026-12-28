# 0078. An accepted review becomes a pull request

Accepted, 2026-12-28

**Decision:** in a project whose `origin` is on GitHub, finishing a review offers to open a pull request with what was accepted. Ruvi makes the branch, the commit and the push, and opens GitHub's page with the pull request filled in. `review_pull_request = false` turns it off.
- **The accepted code goes only to the pull request.** The folder, its branch and its index stay as they are, and `git pull` brings the code after the merge. Code left in the folder too would make that `git pull` refuse.
- **Nothing leaves without a yes.** The question shows the title, the branch, the repository and the files, and starts on "Keep reviewing". A file that Git ignores is refused.
- **The project's repository is only read.** The commit is made in a temporary one that borrows its objects and is deleted at the end.
- **The commit starts from the newest code of the default branch,** and holds only the accepted changes. Where they don't fit, nothing is sent and the message names the file.
- **Only Ruvi's own branches.** A new one is called `ruvi/<title>`, and the push fails if the name exists by then. Nothing is ever replaced: a later push only adds a commit.
- **A later review can go to the same pull request.** Its plugin names the branch, starts from the text that was accepted before, and Ruvi joins the difference to the branch as it is now. Once the default branch has that code, also squashed, a new branch starts there. Such a review never changes the user's files, which lack the first part.
- **A plugin can only name a branch that Ruvi made for it.** It gets a ticket with each branch: an HMAC of plugin, repository and branch, with a key in a file that only the user reads. Ruvi keeps no list of branches. Between the branches of one plugin, only the question tells the user which one it is.
- **The plugin writes the title and the description,** and Ruvi leaves out the parts about code that was not accepted. The user reads them on GitHub's page before they create the pull request.
- **The user's Git, not the project's.** Their key signs when `commit.gpgsign` is on, and their login pushes. No hook or filter runs. If the project's own configuration names a program for signing or for the login, Ruvi refuses and says which setting it is.
- **No password is asked on the terminal.** A locked key fails, and the message says to use `ssh-add`.
- **The review stays open until the push arrived,** so a failure loses nothing and finishing again retries.

**Why:** the work ended in a pull request anyway, after a branch, a commit and a push by hand. Git runs outside the plugins' sandbox here because only the user's key can sign, so everything that a project could use to run a program is left out.

**Limits:**
- Without its plugin's help, another review that changes the same lines doesn't fit until the first pull request is merged.
- Ruvi can't see that a pull request was closed without a merge. While its branch is there, a later review still goes to it.
- A long description is cut to what the page's address can hold.
- A file that is only on the user's own branch can't be sent.
- Git hooks such as `pre-push` don't run. The checks on GitHub do.

**Rejected:**
- Commit in the user's folder: it changes their branch, and mixes their own work with the accepted code.
- `git worktree` in the project: it writes to `.git`, and the project's hooks and filters apply.
- Let the plugin push: it would need the user's keys inside the sandbox.
- Trust a plugin's word for the branch, or only its `ruvi/` name: one plugin could add code to the pull request of another, or of a colleague.
- Remember every branch in a file: a history of the user's work to keep, and to forget in time.
- Use the `gh` program: one more program to install, with a login that can do much more.
