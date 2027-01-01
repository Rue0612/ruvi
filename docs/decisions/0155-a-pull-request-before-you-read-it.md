# 0155. A pull request before you read it

Accepted, 2026-12-28 (Rue). Adds to [0122](./0122-an-accepted-review-becomes-a-pull-request.md) and [0038](./0038-ask-before-applying-what-runs.md).

**Decision:** a plugin can ask to send a review to GitHub before the user read it (`direct: true` in its `pullRequest`). Ruvi asks one question, and the user reads the code on GitHub before they merge.
- **Off for every plugin** until `direct_pull_requests` in `config.toml` names it. Ruvi has no check for secrets of its own, so the user says which plugin they trust to have one.
- **Only the user says yes.** The question is the one of 0122, with "You haven't read this code in Ruvi" first. It starts on "Read it first", and waits until the user stops typing.
- **What can run by itself is always read.** Ruvi looks for the files of 0038 by itself, and here counts more: files that are deleted, and what a manifest named before the change as well as after it.
- **Read too,** and Ruvi says why:
  - a review with a `.gitattributes`, in any folder: it chooses what GitHub shows
  - one that solves a conflict
  - one that goes on a pull request with a `Cargo.toml` or a `.gitattributes` in it, since nobody here knows what those say
  - one that the user typed in: its plugin checked only its own text
  - any review, when a `Cargo.toml` of the project can't be read or the search for them ends early
- **The question says which files are deleted,** since nobody saw it in the review. So does the one of 0122.
- **Once for each review.** It is asked again only after a sending that failed.
- **Only for what the plugin checked.** An update of the changes that doesn't ask again takes it back, also with the question on the screen.
- **Nothing counts as accepted** until it arrived. If the sending fails, the review has no answers, so finishing it can't write unread code to the user's files.
- **The plugin is told** that it went unread (`unread: true`).

**Why:** for small work, reading the same change in Ruvi and then on GitHub is twice the work. GitHub runs the workflow files of a branch as soon as it is pushed, so an unread one could ask for a token that writes, and merge itself. That is why those files never go this way.

**Limits:**
- GitHub's checks run the unread code, its tests and the scripts that a workflow calls, with what those jobs can reach.
- In a public repository the code is public before anybody read it.
- A later review of the same chat shows only what is new. What went unread is on GitHub.
- The manifests are those in the user's folder. One that only the newest code on GitHub has isn't known.

**Rejected:**
- Trust what the plugin says of its files: one that says nothing would skip the review.
- A key for it in the review: the user who opened the review can answer there.
- Accept all of the review and finish it: when the sending fails, unread code would be one key away from the user's files.
- Ask each time the plugin asks: an agent could go on until the user says yes.
