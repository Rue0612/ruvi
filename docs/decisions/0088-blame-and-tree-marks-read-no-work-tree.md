# 0088. Git never reads a work file to blame or to mark it

Accepted, 2026-12-28

**Decision:**
- **Blame** asks Git about the last commit (`blame --no-textconv HEAD`), and Ruvi matches those lines with the buffer itself. A line that differs has no author.
- **The marks of the file tree** don't come from `git status`. Git only lists the index, what is staged and what is untracked. Ruvi compares each file with the index by its hash as it is on disk (`hash-object --no-filters`), and hashes a file again only when it changed.

**Why:** to see the work file, `git blame` and `git status` run the filters that the repository's configuration names. Nothing a repository configures may run (0040, 0081).

**Limits:**
- A file that a filter or line-break setting rewrites can be marked as changed, as its signs are.
- The first read of a folder hashes every tracked file, on a thread of its own. Files over 100 MB get no mark.

**Rejected:**
- `git status` with every filter turned off by name: it depends on listing them all, and on nothing adding one in between.
- `git blame --contents`: runs the clean filter on the text given to it.
