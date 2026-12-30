# 0104. The file tree marks files without `git status`

Accepted, 2026-12-29

**Decision:** the tree marks changed and new files with `ls-files`, `ls-tree` and `hash-object --no-filters`, each run through `safe_git` with the limits of 0075, on a thread of its own, for the files it shows. It runs like the Git signs: in any folder, trusted with `:trust` or not.

**Why:** `git status` runs the clean filters that a repository configures, and nothing a repository configures may run (0040). These commands apply no filter.

**Limits:** a file whose line endings Git converts may show `M`. Files over 10 MiB and links have no mark.

**Rejected:**
- `git status` with each configured filter emptied: one missed name runs a program.
- Marks only in trusted folders: the Git signs already read any repository the same way.
