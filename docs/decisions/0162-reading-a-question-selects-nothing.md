# 0162. Reading a long question never moves the selection

Accepted, 2027-01-01.

**Decision:** in a question longer than the screen, `j`, `k`, the arrows and the wheel only read it. Once its end was on the screen, `<Tab>` and `<S-Tab>`, or `<C-n>` and `<C-p>`, select an answer, and the last line of the question says so. Letters and clicks choose as before. In a question that fits the screen, all of these keys select, as before.

**Why:** the keys did both, one after the other. `j` held until the end went on from the safe answer, such as "Keep reviewing", to the first one, which is the yes. `<CR>` then said yes.

**What it changes for safety:** stricter. The selection stays on the answer it started on until you move it on purpose.

**Rejected:**
- Stop at the last answer instead of going around: the safe answer isn't always the last, and `k` would still select while you read back up.
- Wait a moment before a key selects: nobody can see why a key did nothing, and a slow press still says yes.
