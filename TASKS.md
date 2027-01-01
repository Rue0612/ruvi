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
- `T5.2`: debugger UI (`docs/screens/debug.md`)
- `T7.1`: external plugin API v1
- `T7.2`: plugin supervisor and Linux sandbox
- `T7.3`: package manager with prebuilt plugin releases, and `:packages`
- `T7.6`: the official AI plugins `ruvi-mcp` and `ruvi-harness`, released in their own repositories. What is left of the harness is in its own `TASKS.md`
- `T8.37`: one language inside another has its colors, such as links, bold text and code blocks in Markdown (decision 0148)
- `T8.7`: a plugin setting in `config.toml` can take its text from a file, such as your own rules for agents (decision 0082)
- `T3.3`: pickers for files, text, recent files, open tabs, word, lines, symbols, diagnostics, help, keymaps, commands, themes with live preview and the files changed in Git

## Partly done

- `T4.2a` LSP in the editor. Done: hover, go to, references, rename, code actions, diagnostics, trust dialog, inlay hints, symbols of the file (`gO`) and of the project (`gW`), diagnostics in the file tree, renames there that update the code, and names in the colors the server says, in closed folds too (decision 0159).
- `T4.2b` Completion and format. Done: completion menu, fields of snippets, file paths, automatic imports, signature while typing, format, format on save, work progress window. Missing: `markdownlint`.

## Now

Approved after the list below was written.

| Task | What |
| :--- | :--- |
| `T8.1` | Accepting a review can end in a pull request on GitHub: Ruvi shows what leaves and, after your yes, commits only the accepted code and pushes it to a new branch with your own SSH key. It never merges. **In progress.** |
| `T8.2` | A GitHub plugin, `ruvi-github`, in its own repository and sandbox: it signs in and opens that pull request, so no click is left on GitHub. Ruvi holds no GitHub token. Done in Ruvi (decision 0161) and in the plugin. Left: a test with the real GitHub before its first release. Needs `T8.1`. |
| `T8.3` | "Just make the pull request": one question, without reading the review first. Files that can run by themselves still need the normal review. Off until you list a plugin for it. Done in Ruvi (decision 0155). The agent's tool and the check for secrets are in `ruvi-harness`. |
| `T8.4` | Fewer and better kept libraries, one PR each. Every new library is researched before it is approved. Done. |
| `T8.5` | A page for every screen and each choice on it in `docs/screens/`, to help build a graphical Ruvi later. A PR that changes a screen updates its page and pictures. Done: the editor's screens, listed in `docs/screens/README.md`. |
| `T8.6` | A tray icon while services run in the background: each project working or idle, and "Quit…". Done (decision 0087). |
| `T8.8` | One shared, better looking design for every card, dialog and popup, chosen from drawings before any code. The harness's windows follow the same look. The chosen look is direction A (decision 0099). Done. |
| `T8.10` | A text field in plugin windows, used for a second way to sign in to Antigravity: paste the code. Done in Ruvi. |
| `T8.11` | Dialogs take the mouse, and their cursor stops only on choices. Done in Ruvi. |
| `T8.12` | `:s` marks in the file what it would replace, while you type. Done. |
| `T8.13` | The package screen shows only what is installed. Done. A store to find more is a separate plugin, only drawn for now. |
| `T8.14` | Plugin windows get "Copy the address": Ruvi copies a visible text when you press that choice. Done. |
| `T8.15` | Two plugin permissions, off by default: copying on its own, and reading the clipboard. After `T8.14`. |
| `T8.16` | Claude's sign-in also offers "Paste a code instead". The rest is in `ruvi-harness`. |
| `T8.17` | Everyday keys that are missing compared with Neovim, such as `<C-w>`, `<C-u>` and `<C-r>` in Insert mode, `gcc`, `gU` and `<C-a>`, and `:` commands such as `:d`, `:g`, `:norm`, `:sort` and `:!`. Done. |
| `T8.18` | The end of a file behaves as in Vim, with no extra empty last line, and saving adds a missing final line break, as Neovim does, with a `config.toml` option to turn it off (decisions 0110 and 0112). Done. |
| `T8.19` | `:checkhealth` done. Later: `markdownlint` and a built-in terminal. |
| `T8.20` | A columns layout for the map, to show a board (kanban): the same cards, actions and mouse, open to any plugin. Done. |
| `T8.21` | Ruvi's part of the harness's tool plugins, the terminal one first: two pull requests. Done. The tool is `ruvi-terminal`; what is left is in the `TASKS.md` of `ruvi-harness`. |
| `T8.22` | Actions for a whole map, so a plugin can give the map itself a key, not only its cards (decision 0111). The harness's review map uses it first. Done in Ruvi. |
| `T8.23` | Read a GitHub pull request on the review's map: `:pullrequest {number} [base]`. It shows and takes notes, and never answers on GitHub (decision 0090). Done. |
| `T8.24` | `:github pulls` lists the project's open pull requests, and `<CR>` reads one (decision 0092). Needs `ruvi-github`, which asks GitHub. Done in Ruvi. |
| `T8.25` | A pull request that its author explained is read along the path of its code, tests and help last (decision 0093). Done in Ruvi. Later: a short rule in the `AGENTS.md` of each repository, so that agents write the explanations, the same order for the harness's own reviews, and the notes sent as one comment. |
| `T8.26` | Chat questions and warnings wrap in a narrow window. A permission card is still read whole before it takes an answer. Done. |
| `T8.27` | "Copy the address" in the question that opens a web page. It says "Copied" only when the text reached the system's clipboard; a terminal never confirms, so then it says only that it asked. Done (decision 0149). |
| `T8.28` | Ruvi says on screen when a plugin asked for a site that isn't allowed, without suggesting to allow it, and with a limit on how much it logs. Done (decision 0150). For a plugin's service it is in `services.log`. |
| `T8.29` | The right-click menu opens from the keyboard, at the cursor, and fits small windows. Its page is `docs/screens/context-menu.md`. Done. |
| `T8.30` | Take out the old operator hook of `ruvi-modal`, which no plugin uses. `sa/pattern<CR>` surrounds the text up to the match, as any motion does, and says so when there is none. Done. |
| `T8.31` | One function that finds programs, used everywhere. Done. |
| `T8.32` | Say why an image could not be pasted or attached, on Linux. Done. |
| `T8.33` | Readable grays in the boxes of `catppuccin-mocha` and `high-contrast`. Ruvi's own two themes didn't need it. Done. |
| `T8.34` | Undone text stays reachable while the file is open: `g-`, `g+`, `:undo N`. Done (decision 0146). |
| `T8.35` | Maps with hundreds of cards draw without a pause. Done: a big map that changes took up to 0.2 s, and now about 0.03 s. |
| `T8.36` | A better look for the question before a pull request, drawn with Rue before any code. What it says and does stays. |

## Beta 0.2

| Task | What | Keys |
| :--- | :--- | :--- |
| `T5.3` | Local socket for other programs: `0700` directory, same user only, 8 MB messages, `debug.*` refused until approved. | a key to choose: `<leader>dp` pauses |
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
- `T7.7` Grammars that come already compiled, from a repository of our own, `ruvi-grammars`. Waits until other people use Ruvi: colors and folds are the same, and compiling on the user's machine works (decision 0062). Done in Ruvi: installing them, checked against a list that is still empty (decision 0083). Missing: the first release of `ruvi-grammars`, then the pull request that fills the list.

## Known gaps, not decided

Seen while using or reviewing Ruvi. Each one needs a yes before it is built.

- Saving a file that has hard links breaks them, and pasting a very big folder in the file tree stops the screen until it is copied.
- One invalid line in `.editorconfig` turns the whole file off.
- A file whose name isn't UTF-8 can't be opened from the command line.
- `/` uses the syntax of Rust's regex, so some Vim patterns are errors.
- Warnings in Markdown: `markdownlint` needs Node, and no other tool was good enough yet.
- `ruvi-plugin.toml` has no field for the lowest Ruvi a plugin needs.
