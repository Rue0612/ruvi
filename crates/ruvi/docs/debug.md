# Debugging

Ruvi runs a Rust program or its tests under `codelldb`. Install it once with `ruvi --install-debugger codelldb`.

## Run a program (`run`)

- `<F5>` — Start, or go on when the program is stopped (`debug.continue`)
- `<F2>` — Run this line and stop at the next one (`debug.step_over`)
- `<F1>` — Go into the function that this line calls (`debug.step_into`)
- `<F3>` — Finish this function and stop in the one that called it (`debug.step_out`)
- `<leader>dc` — Go on until the cursor's line, or a breakpoint before it (`debug.run_to_cursor`)
- `<leader>dr` — End the program and run it again (`debug.restart`)
- `<leader>dp` — Pause a program that is running (`debug.pause`)
- `<leader>dq` — End the program (`debug.stop`)
- `<leader>dn` — Choose another program or test (`debug.choose`)

The first `<F5>` asks what to run: the programs, tests and examples of the Cargo project of the open file. With the cursor in a test, that test alone is the first choice. The next ones run the same again: `<leader>dn` asks again. Cargo builds it first, from the saved files: the output says when a file has changes that are not saved.

Debugging runs the project's code, `build.rs` included, so it works only in a folder you trust (`:trust`). It never works in the folders where plugins and agents write.

While the program is stopped, `▶` marks the line that runs next, and the values of the variables show at the end of the lines above it. A value that changed since the last stop has another color, there and in the panel.

When the program panics, it stops on the line that caused it, with the reason under the line. The variables still have the values they had there. A panic that the program catches, such as one that a test expects, stops too. `<F5>` lets it go on.

## Panel (`debug-panel`)

- `<F7>` — Show or hide the panel and the output (`debug.toggle_panel`)
- `<leader>df` — Go to the panel (`debug.focus_panel`)
- `<leader>do` — Go to the output (`debug.focus_output`)
- `<leader>dw` — Watch the variable at the cursor, or no longer (`debug.watch`)
- `<leader>dv` — Show the value of the variable at the cursor in a small window (`debug.value`). `<CR>` opens a part of it, `w` watches it and `<Esc>` closes the window. It also shows when the mouse rests on a variable

In the panel, `j` and `k` move, `<CR>` opens what is selected, `<Tab>` switches to the output, `<Esc>` or `q` goes back to the code, and `:` does too, with the command line open. `l` and `h` open and close a variable. A click and the wheel work too, and a click on a key in the last line (`F2 over`) does the same as the key.

- **Variables** — Those of the selected call. `▸` has parts inside
- **Watch** — The variables you follow, in the call that shows. `w` on a variable adds it or takes it away, and so does a right click
- **Stack** — The calls, the innermost first. `<CR>` on one shows its line and its variables
- **Breakpoints** — `<CR>` on one goes to its line

A variable shown or watched this way is a name, a field or a numbered item, as in `items[1].price`. Ruvi only reads it from the program's memory: it never runs code for it. The list of the watched ones stays while Ruvi is open.

While the panel is open, the file tree opens in its box, not in the sidebar.

The output, under the code, shows what Cargo, the program and the debugger print. Press `<leader>do`, click in the output, or press `<Tab>` from the panel to focus it. In the output, `j`/`k` (or `<Down>`/`<Up>`), `<C-d>`/`<C-u>`, `<PageDown>`/`<PageUp>`, and `g`/`G` (or `<Home>`/`<End>`) scroll through buffered lines, `w` toggles line wrapping (with `h`/`l`, `<Left>`/`<Right>`, `0`, and `$` panning horizontally when unwrapped), `<Tab>` switches back to the panel, and `<Esc>`, `q`, or `<C-c>` returns to the code (`:` opens the command line). The mouse wheel scrolls it too.

## Evaluate an expression (`evaluate`)

- `<leader>de` — Run an expression in the stopped program (`debug.evaluate`)

An expression can call the program's functions and run any code as you. Ruvi shows its whole text and asks each time before it runs. The answer goes to the output.

## Breakpoints (`breakpoints`)

A breakpoint is a line where the debugger stops the program. Its sign is left of the line number, and it moves with the line as you edit.

- `<leader>db` — Put a breakpoint on this line, or take it away (`debug.toggle_breakpoint`)
- `<leader>dB` — Say when it stops, or what it prints (`debug.edit_breakpoint`)

A click where the sign goes, or on the line's number, does the same as `<leader>db`. A right click there also offers the condition or message and, while the program is stopped, to run to that line.

The signs: `●` stops every time, `◆` stops when a condition is met, `◇` prints a message and goes on.

`<leader>dB` opens a form. Leave a field empty to not use it:

- **Stop only when** — An expression, as in `b == 3`. It stops when it is true
- **Stop after hits** — How many times the line must be reached: a number, or one after `>=`, `>`, `==`, `<`, `<=` or `%`. `% 10` stops every tenth time
- **Print, no stop** — A message. `{name}` prints a value

`<Tab>` goes to the next field, `<CR>` saves and `<Esc>` leaves the breakpoint as it was.

A condition and a message run as code inside the debugger, each time the line is reached. Ruvi uses only what you type or paste in this form: it never reads one from the project, a plugin or an agent.

Breakpoints stay while Ruvi is open, also those of files you close. They are not saved to disk, unless you turn it on:

```toml
[history.breakpoints]
enabled = true
keep_days = 30
```

Then the project's breakpoints come back the next time. One with a condition or a message comes back turned off, with a gray sign, because it runs as code. The first time you start the debugger, Ruvi shows them all and asks: turn them on, leave them off (chosen first) or delete them. Saving one in the form of `<leader>dB` turns it on too. They are kept in Ruvi's own data folder (`:help xdg`), which plugins in the sandbox can't change.

## Colors (`debug-colors`)

Theme keys: `debug_breakpoint_fg`, `debug_condition_fg`, `debug_log_fg`, `debug_stopped_fg`, `debug_stopped_bg`, `debug_value_fg`, `debug_changed_fg`.
