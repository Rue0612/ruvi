# 0106. Unknown keys do nothing

Accepted, 2026-12-29

**Decision:** keys that start like a command but are none are dropped, all of them, and the message line names them (`No command for gy`).
- The last ones never run or type by themselves. `<leader>u` and then `x` doesn't delete a character.
- Vim's own prefixes (`g`, `z`, `Z`, `[`, `]`, `<C-w>`) wait for the next key with no time limit, as in Vim. `timeoutlen` counts for mappings only.
- A command of Vim that Ruvi doesn't have yet takes the same keys as in Vim, and says that it is missing. So `gqip` doesn't start to record or paste.
- A key that starts typing (`i`, `s`, `cc`) stays in Normal mode where the text can't change, such as a map or `:help`, and says `E21`, as in Vim.

**Why:** before, the leftovers ran as commands of their own and edited the text. A slow `gu` was an undo, and `gcc` changed the line.

**Limits:**
- Ruvi can't know how many keys an unknown command takes. It drops what was typed up to the first key that fits nothing, and the next one is an ordinary key, as in Vim.
- When a shorter mapping matches the first keys, it runs and the rest is typed again, as in Vim.

**Rejected:**
- Running the last key alone: this is what edited the text.
- A time limit for `g` and `z`: Vim has none, and a slow second key would do something else.
