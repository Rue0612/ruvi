# 0088. Blame reads the last commit, never the work file

Accepted, 2026-12-28

**Decision:** blame asks Git about the last commit (`blame --no-textconv HEAD`), and Ruvi matches those lines with the buffer itself. A line that differs has no author.

**Why:** to see the work file, `git blame` runs the filters that the repository's configuration names. Nothing a repository configures may run (0040, 0081).

**Rejected:**
- `git blame --contents`: runs the clean filter on the text given to it.
