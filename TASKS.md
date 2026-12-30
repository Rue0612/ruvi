# Ruvi Tasks

Every task follows `AGENTS.md` and updates `:help` in the same PR. Code cites the task numbers: never renumber them.

## Done

- `T1.1` to `T1.5`: workspace, text core, terminal, keymaps, startup and config
- `T2.1` to `T2.6`: Vim grammar, splits, persistence, search, Ex commands, watcher, file tree
- `T3.1`: Tree-sitter grammars as packages, colors, folds and indentation
- `T3.2a`, `T3.2b`: key hints, statusline, tabline, sign column, editing kit, external terminal
- `T3.5`: Git signs, staging of hunks, blame, diffs against the index or the last commit, counts of changed lines, marks in the file tree
- `T3.6`: `:help` reference, checked by tests
- `T4.1`: LSP client
- `T5.1`: debug protocol client for `codelldb` (decision 0059)
- `T7.1`: external plugin API v1
- `T7.2`: plugin supervisor and Linux sandbox
- `T7.3`: package manager with prebuilt plugin releases, and `:packages`
- `T7.6`: the official AI plugins `ruvi-mcp` and `ruvi-harness`, released in their own repositories. What is left of the harness is in its own `TASKS.md`
- `T8.7`: a plugin setting in `config.toml` can take its text from a file, such as your own rules for agents (decision 0082)

## Partly done

- `T3.3` Pickers. Done: files, text search and recent files, open tabs, word, help, keymaps and commands. Missing: diagnostics, Git status and themes with live preview. **In progress:** finding what is missing compared with Neovim, here and in `T4.2a` and `T4.2b`.
- `T4.2a` LSP in the editor. Done: hover, go to, references, rename, code actions, diagnostics, trust dialog, inlay hints. Missing: symbols, semantic tokens in folds, diagnostics and LSP renames in the file tree, `:CheckHealth`.
- `T4.2b` Completion and format. Done: completion menu, format, format on save, work progress window. Missing: snippets, buffer and path sources, signature help, `markdownlint`.
- `T5.2` Debugger UI. Done: breakpoints in the editor, and running a program with its panel, output, steps, expressions, changed and watched values, the stop at a panic, the value at the cursor, and the test at the cursor. What is left is in its row under Beta 0.2.

## Now

Approved after the list below was written.

| Task | What |
| :--- | :--- |
| `T7.7` | Grammars that come already compiled, brought forward from v1: Tree-sitter parsers that we build, sign and host in the `ruvi-grammars` repository, downloaded by the package manager, the most used languages first. Linux first (decision 0080). Compiling on the user's machine stays as the fallback (decision 0062). Done in Ruvi: installing them, checked against a list that is still empty (decision 0083). Missing: the first release of `ruvi-grammars`, then the pull request that fills the list. |
| `T8.1` | Accepting a review can end in a pull request on GitHub: Ruvi shows what leaves and, after your yes, commits only the accepted code and pushes it to a new branch with your own SSH key. It never merges. |
| `T8.2` | A GitHub plugin, `ruvi-github`, in its own repository and sandbox: it signs in and opens that pull request, so no click is left on GitHub. Ruvi holds no GitHub token. Needs `T8.1`. |
| `T8.3` | "Just make the pull request": one question, without reading the review first. Files that can run by themselves still need the normal review. Off until you list a plugin for it. Needs `T8.1`. |
| `T8.4` | Fewer and better kept libraries, one PR each. Every new library is researched before it is approved. |
| `T8.5` | A page for every screen and each choice on it in `docs/screens/`, to help build a graphical Ruvi later. A PR that changes a screen updates its page and pictures. Done: the editor's screens, listed in `docs/screens/README.md`. The right-click menu has no page yet. |
| `T8.6` | A tray icon while services run in the background: each project working or idle, and "Quit…". Done in Ruvi (decision 0087): until `ruvi-harness` says when it works, its projects show `running`. |
| `T8.8` | One shared, better looking design for every card, dialog and popup, chosen from drawings before any code. The harness's windows follow the same look. The chosen look is direction A. **In progress.** Merged: the shared box, the key hints, the searches with their file preview, the diagnostics box, the file tree with its side bar and preview, the chat's cards, plugins' windows, the panel under the code for problems and other lists, the review map's boxes and the `:` suggestions. Still to come: long messages, errors, renaming, the `:s` question and the `:` line, drawn and not yet approved. |
| `T8.10` | A text field in plugin windows, used for a second way to sign in to Antigravity: paste the code. Done in Ruvi. |
| `T8.11` | Dialogs take the mouse, and their cursor stops only on choices. Done in Ruvi. |
| `T8.12` | `:s` marks in the file what it would replace, while you type. Done. |
| `T8.13` | The package screen shows only what is installed. Done. A store to find more is a separate plugin, only drawn for now. |
| `T8.14` | Plugin windows get "Copy the address": Ruvi copies a visible text when you press that choice. Done. |
| `T8.15` | Two plugin permissions, off by default: copying on its own, and reading the clipboard. After `T8.14`. |
| `T8.16` | Claude's sign-in also offers "Paste a code instead". **In progress.** |
| `T8.17` | Everyday keys that are missing compared with Neovim, such as `<C-w>`, `<C-u>` and `<C-r>` in Insert mode, `gcc`, `gU` and `<C-a>`, and `:` commands such as `:d`, `:g`, `:norm`, `:sort` and `:!`. Done. |
| `T8.18` | The end of a file behaves as in Vim, with no extra empty last line, and saving adds a missing final line break, as Neovim does, with a `config.toml` option to turn it off (decisions 0110 and 0112). Done. |
| `T8.19` | Later: snippet jumps, file paths and automatic signature help in completion, the missing search keys (`<leader>/`, `ss`, `sd`, `gO`, `gW`, resume), the word under the cursor highlighted, `markdownlint`, `:CheckHealth` and a built-in terminal. |
| `T8.20` | A columns layout for the map, to show a board (kanban): the same cards, actions and mouse, open to any plugin. Done. |
| `T8.21` | Ruvi's part of the harness's tool plugins, the terminal one first: two pull requests. Done: both are merged. The screens are being redrawn: watching the agent opens a new terminal window. Testing a program together with the agent, in a shared terminal, comes after the terminal tool. |
| `T8.22` | Actions for a whole map, so a plugin can give the map itself a key, not only its cards (decision 0111). The harness's review map uses it first. Done in Ruvi. |

## Beta 0.2

| Task | What | Keys |
| :--- | :--- | :--- |
| `T3.7` | Options to save automatically and to close old files automatically, never one with unsaved changes. The rest is done: every open file is a tab, with a preview tab (decision 0048), and a picker for the open ones. | |
| `T5.2` | Debugger UI: saved breakpoints. Screens approved, with Visual Studio and JetBrains as the model. | `<F5>`, `<F1>` to `<F3>`, `<F7>`, `<leader>d`, `<leader>b` |
| `T5.3` | Local socket for other programs: `0700` directory, same user only, 8 MB messages, `debug.*` refused until approved. Needs `T5.2`. | a key to choose: `<leader>dp` pauses |
| `T6.1` | Inspect other branches and worktrees without touching the working tree. | `<leader>gB`, `<leader>gw` |
| `T6.3` | Animations that any key interrupts: smooth scroll, cursor, yank, jump, floats, tabs. No CPU use when idle. | |
| `T6.4` | `:WhySlow`, `:FlightRecorder`, and benchmarks: cold start under 15 ms, key to frame under 4 ms at p99. Needs `T5.3`, `T6.1` and `T6.3`. | |

## v1

- `T7.4` User config written in Rust (`~/.config/ruvi/src/main.rs`), run as a local plugin.
- `T7.5` More grammars, the full Mason registry, and a first `ruvi-gui`, where splits come back as an option (decision 0051).

## Later, not scheduled

- `T9.1` A standard editing mode with the mouse and common keys, no Vim modes (decision 0011).
- `T9.2` Folders that group tabs.
- `T9.3` A tab bar that scrolls, as an option next to the pages of decision 0048.
- `T9.4` Tabs in a side bar, as in the Arc browser.
- `T9.5` A hidden tab bar that shows when the mouse reaches the edge of the screen, or in the center with a key.
- `T9.6` A tab dragged out of Ruvi moves to a Ruvi in another terminal: its unsaved text, cursor and undo go along, and the original closes only after the new one confirms, so a file keeps one owner. `ruvi --services` could carry it. To check: whether a terminal reports the mouse released outside its window; a key or the right-click menu otherwise.
- `T9.7` In the graphical Ruvi only: a live picture-in-picture, inside Ruvi, of what an agent does in a program it is testing.
- `T8.9` Much later: a plugin that changes how every screen looks.
