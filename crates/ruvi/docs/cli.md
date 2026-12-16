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
- `--update-grammar <LANG|all>...` — Update grammars to the catalog's pinned commits (`all` = every installed one)
- `--rollback-grammar <LANG>...` — Swap grammars back to their previous version
- `--list-grammars` — List installed and installable grammars

## Language servers

- `--install-server <SERVER>...` — Install servers from the catalog (`rust_analyzer,lua_ls`)
- `--remove-server <SERVER>...` — Uninstall servers installed by Ruvi
- `--update-server <SERVER|all>...` — Update servers to the catalog's pinned versions
- `--rollback-server <SERVER>...` — Swap servers back to their previous version
- `--list-servers` — List known servers and where each was found

See `:help lsp` for the catalog and custom `[[server]]` entries.

## External plugins

- `--install-plugin <PLUGIN|all>...` — Fetch external plugins listed as `[plugins.<name>]` in `config.toml`
- `--update-plugin <PLUGIN|all>...` — Move plugins to the newest release that matches `version` in `config.toml`
- `--remove-plugin <PLUGIN>...` — Remove plugins (kept as the previous version)
- `--rollback-plugin <PLUGIN>...` — Swap plugins back to their previous version
- `--list-plugins` — Show `[plugins.<name>]` tables and installed plugins

See `:help packages` for `[plugins.<name>]` tables.

`--sandbox-exec` is internal: Ruvi starts plugins through it on Linux (`:help plugin-sandbox`). It is not meant to be typed and is not in `--help`.

## Sync

- `--sync` — Install everything `config.toml` and `packages.lock` ask for, at the locked versions

Installs, updates and removals record exact versions in `packages.lock` and
can be undone (`:help packages`).
