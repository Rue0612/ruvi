# 0078. An accepted review becomes a pull request

Accepted, 2026-12-28

**Decision:** in a project whose `origin` is on GitHub, finishing a review offers to open a pull request with what was accepted. Ruvi makes the branch, the commit and the push, and opens GitHub's page with the pull request filled in. `review_pull_request = false` turns it off.
- **The accepted code goes only to the pull request.** The folder, its branch and its index stay as they are, and `git pull` brings the code after the merge. Code left in the folder too would make that `git pull` refuse.
- **Nothing leaves without a yes.** The question shows the title, the branch, the repository and the files, and starts on "Keep reviewing". A file that Git ignores is refused.
- **The project's repository is only read.** The commit is made in a temporary one that borrows its objects and is deleted at the end.
- **The commit starts from the newest code of the default branch,** and holds only the accepted changes. Where they don't fit, nothing is sent and the message names the file.
- **Only new branches.** They are called `ruvi/<title>`, and the push fails if the name exists by then. Ruvi never pushes to another branch.
- **The user's Git, not the project's.** Their key signs when `commit.gpgsign` is on, and their login pushes. No hook or filter runs. If the project's own configuration names a program for signing or for the login, Ruvi refuses and says which setting it is.
- **No password is asked on the terminal.** A locked key fails, and the message says to use `ssh-add`.
- **The review stays open until the push arrived,** so a failure loses nothing and finishing again retries.

**Why:** the work ended in a pull request anyway, after a branch, a commit and a push by hand. Git runs outside the plugins' sandbox here because only the user's key can sign, so everything that a project could use to run a program is left out.

**Limits:**
- Another review that changes the same lines doesn't fit until the first pull request is merged.
- A file that is only on the user's own branch can't be sent.
- Git hooks such as `pre-push` don't run. The checks on GitHub do.

**Rejected:**
- Commit in the user's folder: it changes their branch, and mixes their own work with the accepted code.
- `git worktree` in the project: it writes to `.git`, and the project's hooks and filters apply.
- Let the plugin push: it would need the user's keys inside the sandbox.
- Use the `gh` program: one more program to install, with a login that can do much more.
