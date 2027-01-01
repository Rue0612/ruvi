# 0122. An accepted review becomes a pull request

Accepted, 2026-12-28

**Decision:** in a project whose `origin` is on GitHub, finishing a review offers to open a pull request with what was accepted. Ruvi makes the branch, the commit and the push, and opens GitHub's page with the pull request filled in. `review_pull_request = false` turns it off.
- **The accepted code goes only to the pull request.** The folder, its branch and its index stay as they are, and `git pull` brings the code after the merge. Code left in the folder too would make that `git pull` refuse.
- **Nothing leaves without a yes.** The question shows the repository, the branch, every file and the title, in that order: what Ruvi knows comes before what others wrote. What others wrote, the title included, is whole and in lists. An answer is about the text on screen: when that changes, the answer does nothing and Ruvi says so. It starts on "Keep reviewing". A file that Git ignores is refused, by the project's lists or by the user's own. So is one with a Git filter, which can encrypt it and which Ruvi doesn't run.
- **The project's repository is only read.** The commit is made in a temporary one that is deleted at the end. It gets what it needs from GitHub, where Git checks every hash, and nothing from the project's objects. Only the texts that are needed are fetched.
- **The commit starts from the newest code of the default branch,** and holds only the accepted changes. Where they don't fit, nothing is sent and the message names the file. Where they are joined with newer code, which the review didn't show, the message after the push names the file too.
- **Only Ruvi's own branches.** A new one is called `ruvi/<title>`, and the push fails if the name exists by then. Nothing is ever replaced: a later push only adds a commit.
- **A later review can go to the same pull request.** Its plugin names the branch, starts from the text that was accepted before, and Ruvi joins the difference to the branch as it is now. Once the default branch has that code, also squashed, a new branch starts there, whatever has the old name by then. Such a review never changes the user's files, which lack the first part.
- **A review can solve a conflict with the default branch.** For a file that the pull request has already, it then starts from the user's own file, after their `git pull`, and shows what the pull request changes in the newest code. The question says that the newest code comes into the branch. Ruvi merges the two itself, from GitHub's own commits, and takes only those files from the review. The commit comes after both. Nothing is sent when another file doesn't fit, when the user's file isn't as the newest one where it matters, or when somebody else's change on the branch would be lost.
- **A plugin can only go on from what Ruvi sent for it.** It gets a ticket with each push: the repository, the branch, the commit and a hash of each accepted text, with an HMAC of those and the plugin. The key is in a file that only the user reads. A review that continues must start from those texts, so what the user reads around a change is what they accepted before. Ruvi keeps no list of branches. Between the branches of one plugin, only the question tells the user which one it is.
- **The plugin writes the title and the description,** and Ruvi leaves out the parts about code that was not accepted. The user reads them on GitHub's page before they create the pull request.
- **The user's Git, not the project's.** Their key signs when `commit.gpgsign` is on, and their login pushes. No hook or filter runs. If the project's own configuration chooses the key, whether to sign, or a program for either, Ruvi refuses and says which setting it is. It may choose the name and address, as many projects for work do, and then the question shows them.
- **No password is asked on the terminal.** A locked key fails, and the message says to use `ssh-add`.
- **The review stays open until the push arrived,** so a failure loses nothing and finishing again retries. When the connection ends during the push, Ruvi looks whether the branch is there, and says so if it can't tell.
- **Not where plugins could read the key.** When Ruvi's own files are in the project, as in an opened home folder, there are no pull requests.

**Why:** the work ended in a pull request anyway, after a branch, a commit and a push by hand. Git runs outside the plugins' sandbox here because only the user's key can sign, so everything that a project could use to run a program is left out.

**Limits:**
- Without its plugin's help, another review that changes the same lines doesn't fit until the first pull request is merged.
- Files that both sides changed in different places are merged without a review, as GitHub does.
- A conflict that ends with the file as it is on the default branch leaves nothing to review, so it is solved on GitHub.
- Ruvi can't see that a pull request was closed without a merge. While its branch is there, a later review still goes to it.
- A long description is cut to what the page's address can hold.
- A file that is only on the user's own branch can't be sent.
- The checks of a repository can run the code at the push, before the pull request exists.
- A sending has three minutes, and nothing but closing Ruvi stops it earlier.
- With `$HOME` open as a project, a plugin with `project-read` reads the key, like everything else there. With it, a plugin could make tickets of its own: both the branch and the earlier text that a later review starts from would be its word alone. The question still shows the branch, and GitHub the real change.
- Git hooks such as `pre-push` don't run. The checks on GitHub do.

**Rejected:**
- Give the commit of a solved conflict a second parent, and merge nothing: it would say that the default branch is all in, and lines that the agent dropped would be gone without the user seeing it.
- Commit in the user's folder: it changes their branch, and mixes their own work with the accepted code.
- `git worktree` in the project: it writes to `.git`, and the project's hooks and filters apply.
- Let the plugin push: it would need the user's keys inside the sandbox.
- Trust a plugin's word for the branch, or only its `ruvi/` name: one plugin could add code to the pull request of another, or of a colleague.
- Borrow the project's objects, to fetch less: Git doesn't check them when it reads them.
- Remember every branch in a file: a history of the user's work to keep, and to forget in time.
- Use the `gh` program: one more program to install, with a login that can do much more.
