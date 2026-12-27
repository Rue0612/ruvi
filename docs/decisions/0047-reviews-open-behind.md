# 0047. A review opens without taking you to it

Accepted, 2026-12-26

**Decision:** `review/propose` opens the review's tab behind the current one. You go there with `<CR>` on its block in the chat, the pending list (`<leader>hp`) or the tabs.
- A walkthrough of the review opens behind too. One that opens as a map shows the map each time you open the review (0061).
- A message and `N pending` in the statusline say that it waits.
- Finishing the review goes back to where you opened it from. A review that ends while you are elsewhere doesn't move you.
- Visits you didn't make don't count for `<S-Tab>`.

**Why:** an agent finishes when it finishes, not when you ask. A tab that opens by itself takes the keys of what you are typing.

**Rejected:**
- Open it once you stop typing, like a question (0044): it still replaces what you are reading.
