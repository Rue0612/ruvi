# Command Line

```text
ruvi [OPTIONS] [FILE[:LINE[:COL]]]...
```

- `FILE`, `FILE:LINE`, `FILE:LINE:COL` — Open files, at a line and column
- `+LINE` — Go to a line of the first file
- `<dir>` — Open a folder with the file tree
- `--help` / `--version` — Usage / version

The options below run and exit, without opening the editor. More in `:help packages`.

## Grammar packages

- `--install-grammar <LANG>...` — Install grammars (`rust,lua`)
- `--remove-grammar <LANG>...` — Remove grammars
- `--update-grammar <LANG|all>...` — Update to the catalog's version
- `--rollback-grammar <LANG>...` — Back to the previous version
- `--list-grammars` — List grammars

They are installed in `~/.local/share/ruvi/grammars` already compiled where `:help packages` says so. The others need `git` and a C compiler. Add or replace catalog entries in `~/.config/ruvi/grammars.toml`.

## Language servers

- `--install-server <SERVER>...` — Install servers (`rust_analyzer,lua_ls`)
- `--remove-server <SERVER>...` — Remove servers Ruvi installed
- `--update-server <SERVER|all>...` — Update to the catalog's version
- `--rollback-server <SERVER>...` — Back to the previous version
- `--list-servers` — List servers and where each was found

## Debuggers

- `--install-debugger <DEBUGGER>...` — Install (`codelldb`), or update to the version this Ruvi uses
- `--remove-debugger <DEBUGGER>...` — Delete it
- `--list-debuggers` — List debuggers and what is installed

## External plugins

- `--install-plugin <PLUGIN|all>...` — Install plugins listed in `config.toml`
- `--update-plugin <PLUGIN|all>...` — Newest release that matches `version`
- `--remove-plugin <PLUGIN>...` — Remove plugins
- `--rollback-plugin <PLUGIN>...` — Back to the previous version
- `--list-plugins` — List plugins

`--sandbox-exec` is internal: Ruvi starts plugins through it on Linux.

## Sync

- `--sync` — Install everything `config.toml` and `packages.lock` ask for

## Log

Ruvi writes its warnings and errors to `~/.local/state/ruvi/ruvi.log`, which only you can read. One record is one line, with its time in UTC; a character that would break the line or hide in it shows as its code, such as `<U+001B>`.

`RUVI_LOG` says what else is written, as a comma separated list:

- a level: `off`, `error`, `warn` (the default), `info`, `debug` or `trace`
- `target=level`, for one part of Ruvi: `ruvi::lsp`, `ruvi::plugin`, or a module such as `ruvi_core`
- a target alone, for all of its levels

The longest target that fits a record wins, and a list that names only targets writes nothing else. With a mistake anywhere in the list, the default is used.

```sh
RUVI_LOG=warn,ruvi::lsp=debug ruvi
```
