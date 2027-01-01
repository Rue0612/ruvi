# 0092. A plugin lists the pull requests, and Ruvi draws them

Accepted, 2026-12-29

**Decision:** `ruvi-github` asks GitHub which pull requests are open, and Ruvi shows them in a tab of its own. `<CR>` reads one as decision 0090 says.
- **A capability of its own, `pull-requests`,** with two messages. The plugin sends `pull-request/browse`; Ruvi answers by asking it `pull-request/list` for a repository. One that wasn't granted gets no question.
- **The plugin learns `owner/name`,** from the project's `origin`, and nothing else of the project: no code, branch or path.
- **What the plugin says is never trusted as code.** Ruvi gets the code from GitHub itself, only from the repository that the list is of. When GitHub has a newer commit than the list, Ruvi shows the newer one. The page that `o` opens has an address that Ruvi makes from the repository and the number.
- **The base comes from the list,** so nobody types it. It is always on the screen, and in the color of a warning when it is not the default branch.
- **Titles, names and texts are a stranger's.** Hidden characters show as their codes, and each field has a longest length.
- **Nothing is asked without the user:** the list is read when it opens and on `r`.
- **Nothing is kept on disk.** How far each one was read is in memory, as in 0090.
- **100 at most,** in one answer. A text that was cut to fit says so, so that it never looks like one the author left empty.

**Why:** the token and the network stay in the plugin's sandbox, and the code stays out of it. Drawn by Ruvi, the list has the same keys and look in every front end, and knows what was already read.

**Limit:** a plugin that lies can show a wrong title or a wrong base. It can't show code that is not on GitHub, or of another repository.

**Rejected:**
- The plugin draws it with `ui/open`: it would need `project-read` to know the repository, couldn't show what was read, and Ruvi would take from it a request to open any pull request.
- Ruvi asks GitHub: it would hold the token and go to the network by itself (0086).
- Ask again every few minutes: network use that the user didn't ask for, and few questions an hour are allowed without a sign-in.
