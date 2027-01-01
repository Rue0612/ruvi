# 0151. More ways to give lines to a program

Accepted, 2027-01-01

**Decision:** `:[range]w !{command}`, `!{motion}`, `!!` and `!` on a selection exist, and `:r` also takes a file.
- **The rules of [0105](./0105-a-typed-line-can-run-a-program.md) hold for all of them,** through the same check. `!{motion}` runs nothing by itself: it writes the lines on the `:` line (`.,.+2!`), and the user types the program and confirms it with Enter.
- **`.` doesn't run a program again,** and says so. It doesn't repeat an older change either. `!{motion}`, `!` and Enter run the last program on other lines.
- **`:w !` shows what the program prints, as `:!` does.** It saves nothing, so it works in a read-only view too. The program gets the last line break that a save would write (0112).
- **`:r {file}` runs nothing,** so a macro, `:g` and a shortcut may use it, like `:e`. It reads a plain text file of up to 10 MiB, at once: never a pipe or a device, nor a file that isn't UTF-8.

**Why:** these are the usual ways in Vim to pass part of a file through `sort` or `jq`, and the way in stays the one that 0105 guards.

**Rejected:**
- `.` that runs the program again, like Vim: a key would run a program without a typed line.
- `.` that writes the line again and waits for Enter: `!{motion}` and `!` already do that with one key more.
- Reading what isn't text with replacement characters, as `:e` does in a read-only file: here the damage would be saved.
