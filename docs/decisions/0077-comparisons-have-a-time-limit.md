# 0077. Comparing two texts has a time limit

Accepted, 2026-12-28.

**Decision:** `ruvi_core::diff` compares texts with the `similar` crate, always with a deadline of 200 ms. Past it, the hunks still turn the old text into the new one, but some hold more lines than they need to.

**Why:** reviews, side-by-side diffs and Git signs compare texts that a project or an agent wrote, and the editor waits for some of them. `similar` can stop on time. It also has no `unsafe` code and needs no other crate.

**Limits:**
- The deadline is checked between steps, so a very large file can take somewhat longer.
- Two comparisons of the same large texts can stop at different points and give different hunks. A review keeps a decision only for a hunk that is still the same.

**Rejected:**
- `gix-imara-diff`, used until now, and `imara-diff`: they have no deadline.
- Refusing large files: a limit low enough to help would leave out normal files.
- Only moving the work to a thread: it would still use the processor for as long as it takes.
