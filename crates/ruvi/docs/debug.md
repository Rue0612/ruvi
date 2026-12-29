# Debugging

Ruvi can't run a program under the debugger yet. For now you can mark where it should stop.

## Breakpoints (`breakpoints`)

A breakpoint is a line where the debugger stops the program. Its sign is left of the line number, and it moves with the line as you edit.

- `<leader>db` — Put a breakpoint on this line, or take it away (`debug.toggle_breakpoint`)
- `<leader>dB` — Say when it stops, or what it prints (`debug.edit_breakpoint`)

A click where the sign goes, or on the line's number, does the same as `<leader>db`.

The signs: `●` stops every time, `◆` stops when a condition is met, `◇` prints a message and goes on.

`<leader>dB` opens a form. Leave a field empty to not use it:

- **Stop only when** — An expression, as in `b == 3`. It stops when it is true
- **Stop after hits** — How many times the line must be reached: a number, or one after `>=`, `>`, `==`, `<`, `<=` or `%`. `% 10` stops every tenth time
- **Print, no stop** — A message. `{name}` prints a value

`<Tab>` goes to the next field, `<CR>` saves and `<Esc>` leaves the breakpoint as it was.

A condition and a message run as code inside the debugger, each time the line is reached. Ruvi uses only what you type or paste in this form: it never reads one from the project, a plugin or an agent.

Breakpoints stay while Ruvi is open, also those of files you close. They are not saved to disk.

Theme keys: `debug_breakpoint_fg`, `debug_condition_fg`, `debug_log_fg`.
