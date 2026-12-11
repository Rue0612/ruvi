# Command Line

```text
ruvi [OPTIONS] [FILE[:LINE[:COL]]]...
```

- `FILE`, `FILE:LINE`, `FILE:LINE:COL` — Open files; the cursor jumps to the line and column
- `+LINE` — Jump to a line in the first file
- `<dir>` — Open a directory with the file tree (`:help file_tree`)
- `--help` / `--version` — Print usage / version and exit

## Grammar packages

Tree-sitter grammars are packages in `~/.local/share/ruvi/grammars` (`:help grammars`).
These commands run instead of the editor and then exit:

- `--install-grammar <LANG>...` — Build and install grammars from the catalog (`rust,lua`)
- `--remove-grammar <LANG>...` — Uninstall grammars
- `--update-grammar <LANG|all>...` — Reinstall grammars (`all` = every installed one)
- `--list-grammars` — List installed and installable grammars

## Language servers

- `--install-server <SERVER>...` — Install servers from the catalog (`rust_analyzer,lua_ls`)
- `--remove-server <SERVER>...` — Uninstall servers installed by Ruvi
- `--list-servers` — List known servers and where each was found

See `:help lsp` for the catalog and custom `[[server]]` entries.
