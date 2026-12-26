# Code Review

A review opens in its own tab with the review bar along the bottom row. The base text is read-only, and the proposed text sits in a draft buffer you can edit before finishing. Nothing changes on disk or in your open buffers until you finish the review.

## Keys

- `<leader>hah` — Accept the hunk under the cursor
- `<leader>hrh` — Reject the hunk under the cursor (opens `:ReviewRejectHunk ` to enter a reason)
- `<leader>haf` — Accept every hunk of the current file (asks first if any hunk was never under the cursor)
- `<leader>hrf` — Reject every hunk of the current file (opens `:ReviewRejectFile ` to enter a reason)
- `<leader>hf` — Finish the review and apply accepted hunks
- `<leader>hq` — Quit the review without applying anything
- `<leader>htv` — Toggle the diff view between side by side, inline, and recommended

## Navigation

- `]c` — Jump to the next change; at the last change of a file, moves to the first change of the next file with changes
- `[c` — Jump to the previous change; at the first change of a file, moves to the last change of the previous file with changes

## Commands

- `:ReviewRejectHunk {reason}` — Reject the hunk under the cursor with `{reason}`
- `:ReviewRejectFile {reason}` — Reject every hunk of the current file with `{reason}`

## Finishing and Pending Hunks

Each hunk starts as **pending** (`·`) until you accept (`✓`) or reject (`✗`) it.

- Only **accepted** hunks are applied when you finish a review.
- Any **pending** hunks remaining on finish are counted as rejected and discarded once you confirm.
- Pressing `<leader>hf` while pending hunks remain — or when an accepted file can run on its own (such as `build.rs`, `Cargo.toml`, or hooks) — opens a confirmation dialog that defaults to **Keep reviewing**, so an accidental `<CR>` applies nothing.
- Closing a review window or pressing `<leader>hq` cancels the review without applying any changes.
