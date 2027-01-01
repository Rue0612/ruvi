# Debugger

Runs a Rust program or its tests, stops it where the user asked, and shows its values. Pictures: the `catppuccin-mocha` theme, 100×28 cells.

## What it is for

To see what a program does, line by line. `:help debug` lists every key.

## States

### 1. Choosing what to run

The first `<F5>` asks. The next ones run the same again.

![What do you want to run?](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/1-choose.png)

With the cursor in a test, that test alone is the first choice:

![The test at the cursor](https://raw.githubusercontent.com/Rue0612/ruvi-media/33aa12e9f1450d4989f545ecab7870bbd66bd9a3/ruvi/debugger-test/choose.png)

### 2. Stopped

The panel is at the left and the output under the code. The line that runs next has its own sign and color, and the values of the variables show at the end of the lines above it. The last line of the screen says what the keys do.

![A stopped program](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/2-stopped.png)

### 3. In the panel

It has the variables, the calls and the breakpoints. The selected row is lit only while the panel has the keys.

![The panel with the keys](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/6-panel.png)

### 4. Changed and watched values

What changed since the last stop has another color, in the panel and beside the code. Watch keeps the variables the user follows, in the call that shows.

![A changed value and the watched ones](https://raw.githubusercontent.com/Rue0612/ruvi-media/2c871ad6ec3f8b947c2b27bd2770dce2002bd6b2/ruvi/debugger-watch/1-watch.png)

A right click on a variable adds it or takes it away:

![The menu of a variable](https://raw.githubusercontent.com/Rue0612/ruvi-media/2c871ad6ec3f8b947c2b27bd2770dce2002bd6b2/ruvi/debugger-watch/2-menu.png)

### 5. A panic

The line that caused it, not the one in Rust's own code, with the reason under it. The sign and the state in the statusline have the color of an error.

![A program that panicked](https://raw.githubusercontent.com/Rue0612/ruvi-media/526e5a2f6050354057983e8c2ef2b1ba19e06f0c/ruvi/debugger-panic/panic.png)

### 6. A click beside a line

A click where the sign goes, or on the line's number, sets a breakpoint or takes it away. A right click opens a menu.

![The menu of a line](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/3-menu.png)

### 7. When a breakpoint stops, or what it prints

![The form of a breakpoint](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/7-form.png)

### 8. The value at the cursor

A small window next to the variable, with its type and its parts. It opens when the mouse rests on the name, and then the code keeps the keys:

![The value under the mouse](https://raw.githubusercontent.com/Rue0612/ruvi-media/ce7b21e0904cb2437974960e19a9f499fe6fa924/ruvi/debugger-value/hover.png)

Opened by key, or clicked, it takes the keys. It closes when the cursor moves or the program goes on.

![A part of the value open](https://raw.githubusercontent.com/Rue0612/ruvi-media/ce7b21e0904cb2437974960e19a9f499fe6fa924/ruvi/debugger-value/keys.png)

### 9. Evaluating an expression

First the text, then a question that shows all of it, with Cancel selected. The answer goes to the output.

![The expression](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/4-evaluate.png)

![The question](https://raw.githubusercontent.com/Rue0612/ruvi-media/3f7389924b078b484b6bfe7a7331178c8160f60c/ruvi/debugger-run/5-ask.png)

### 10. Saved breakpoints

Only with `[history.breakpoints]` on. Those with a condition or a message come back turned off, with a gray sign:

![Breakpoints that came back](https://raw.githubusercontent.com/Rue0612/ruvi-media/6c7f253cc5148fafbce1f589a3a86ce74013c65d/ruvi/debugger-saved/back.png)

The first start shows all of them and asks, with "Leave them off" selected:

![The question about saved breakpoints](https://raw.githubusercontent.com/Rue0612/ruvi-media/6c7f253cc5148fafbce1f589a3a86ce74013c65d/ruvi/debugger-saved/ask.png)

### 11. In the output

The output takes the keys: its title says so and, when scrolled up, by how many lines.

![The output with the keys](https://raw.githubusercontent.com/Rue0612/ruvi-media/129974c9007050ef783e40d71b894426274aec6d/ruvi/stitch-round-2026-12-31/599-saida-cursor.png)

## Actions

| `config.toml` name | Key | What it does |
| --- | --- | --- |
| `debug.continue` | `<F5>` | Start, or go on |
| `debug.step_over` / `step_into` / `step_out` | `<F2>` / `<F1>` / `<F3>` | Step |
| `debug.run_to_cursor` | `<leader>dc` | Go on until the cursor's line |
| `debug.restart` / `pause` / `stop` | `<leader>dr` / `dp` / `dq` | Run again, pause, end |
| `debug.choose` | `<leader>dn` | Choose another program or test |
| `debug.toggle_panel` / `focus_panel` | `<F7>` / `<leader>df` | Show or hide the panel and output, go to the panel |
| `debug.focus_output` | `<leader>do` | Go to the output; `j`/`k`, `Ctrl-u`/`Ctrl-d`, `g`/`G` scroll, `Tab` goes to the panel |
| `debug.value` | `<leader>dv` | Show the value at the cursor |
| `debug.watch` | `<leader>dw` | Watch the variable at the cursor, or no longer; `w` in the panel |
| `debug.evaluate` | `<leader>de` | Run an expression |
| `debug.toggle_breakpoint` / `edit_breakpoint` | `<leader>db` / `dB` | Breakpoint, and its form |

Everything takes the mouse too: the panel, the wheel over the output, the windows, and the key hints in the last line.

## Colors

| What | Theme key |
| --- | --- |
| Signs: plain, with a condition, that print | `debug_breakpoint_fg`, `debug_condition_fg`, `debug_log_fg` |
| The sign of a saved one that is off | `gutter_fg` |
| The line that runs next | `debug_stopped_fg`, `debug_stopped_bg` |
| "this test" in the choices | `debug_log_fg` |
| Values after the code | `debug_value_fg` |
| Less important text: places in the panel, build output, key hints | `debug_faint_fg` |
| A panic: its sign, its reason and the state | `diagnostic_error_fg` |
| Changed since the last stop | `debug_changed_fg` |
| Windows | the shared box (decision 0099) |

## Idea or terminal

Any front end keeps the parts, the values beside the code and the question before an expression. Only the terminal forces the signs to be letters.

## Choices

- Visual Studio and the JetBrains editors are the model for how it looks and behaves (Rue, 2026-12-29).
- The panel takes the place of the file tree's sidebar while it is open. The tree then opens in its box, and is back in the sidebar after `<F7>`.
- It always stops at a panic, before the values are gone. No option turns it off: `<F5>` goes on.
- A variable that is watched or shown at the cursor is only read from the program's memory. It never runs code, so it needs no question, and `total(x)` can't be watched.
- Conditions, messages and expressions run code, so they come only from what the user types in these windows ([decision 0059](../decisions/0059-the-debugger-talks-over-pipes.md)).
- Breakpoints are kept between sessions only when the user turns it on, for 30 days, in Ruvi's own folder ([decision 0049](../decisions/0049-histories-are-opt-in.md)).
