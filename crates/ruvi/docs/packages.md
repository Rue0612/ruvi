# Packages (grammars, language servers and plugins)

`config.toml` says what to install, and `packages.lock` pins the exact versions, like cargo. Keep both in your dotfiles to get the same setup elsewhere. Don't edit the lock by hand.

- A failed install changes nothing: the old version stays.
- A download, with `git` too, stops after 512 MiB, one hour, or a minute without progress. A package stops unpacking at 1 GiB or 100,000 files, and a single `.gz` file at 512 MiB.
- The replaced version is kept, so any change can be rolled back.
- Only one Ruvi changes packages at a time.
- Ruvi never uses npm or your system's package manager.

## Sync

After the first screen, Ruvi installs what `ensure_installed`, the `[plugin.<name>]` tables and the lock list, in the background. A new plugin works at once. If something fails, a message says so and the next start tries again.

- Servers already in `$PATH` are used as they are.
- `jsonls` can't be installed by Ruvi: it shows the command to run.
- Packages you didn't list are left alone.

## Updating

Versions change only when you ask: `ruvi --update-grammar all`, `ruvi --update-server all`, `ruvi --update-plugin all`, or `u` in `:packages`.

## Grammars

A grammar is code that runs inside Ruvi. Ruvi fetches its source with `git`, at the commit in `packages.lock`, and compiles it on your machine. That needs `git` and a C compiler. No grammar comes already compiled for now.

### One language inside another

A part of a file in another language has the colors of that language: a code block in Markdown, or the scripts and styles of an HTML page.

- The grammar of that language has to be installed. Coloring never installs or compiles one.
- A code block names its language after the three backticks, by the grammar's name (`rust`) or a file extension (`rs`). `shell` and `golang` work too.
- Links, bold text and code between backticks in Markdown come from the grammar `markdown_inline`, which `markdown` installs.
- At most three languages deep, such as CSS in HTML in Markdown.
- Folds and indentation follow the language of the file only.

## External plugins

```toml
[plugin.harness]
url     = "https://github.com/someone/ruvi-harness"
version = "1.2"
allow   = ["ui"]
```

- `[plugin.<name>]` — The header is the name: letters, digits, `_` and `-`
- `url` — `https://...`, `ssh://...`, `git@host:path` or an absolute path
- `version` — As in `Cargo.toml`: `"1.2"` is any `1.x` from `1.2.0`, `"=1.2.3"` is exact, `">=1, <2"` works. It matches release tags (`v1.2.3` or `1.2.3`). Pre-releases need to be named
- `rev` — A full 40-character commit, instead of `version`. Installs only the source, for the plugin's developer
- `allow` — Permissions you grant; none by default (`:help capabilities`)
- `sites` — Sites it may reach on the internet, such as `["api.example.com"]`; none by default (`:help plugin-sites`)
- `env` — Environment variables to pass; none of your API keys by default (`:help plugin-env`)
- `allow_unsandboxed` — `true` lets it run where Ruvi has no sandbox, such as macOS and Windows. Without it, the plugin doesn't start there (`:help allow_unsandboxed`)
- `memory_mb`, `cpu_cores` — The most memory and processor it may use; `256` and `1` by default (`:help plugin-limits`)
- `[plugin.<name>.service]` — Lets the plugin's service run, with its own `allow`, `memory_mb` and `cpu_cores` (`:help plugin-service`)
- `[plugin.<name>.config.*]` — The plugin's own options. The text of one can be in a file: `rules = { file = "~/rules.md" }` (`:help plugin-config-file`)
- `[[plugin.<name>.projects]]` — Overrides for one folder: `path` (absolute or `~/...`), and its own `allow`, `sites`, `env`, `config` and `service`. The longest matching path wins. Write the real path: through a link, except on the way to your home folder, it only takes permissions away. A project you open through a link in such a folder keeps the limits of that folder, and a link in a plugin's own folder brings no permissions

How they install:

- The lock records the release and its commit. If a tag moves to another commit, Ruvi refuses it.
- Ruvi downloads the source and the prebuilt executable for your platform, checked by SHA-256. It never builds a plugin, and nothing from it runs on install.
- A bad entry is reported and skipped.
- A plugin you removed from `config.toml` stays until `ruvi --remove-plugin <name>`.

### Sidecars

Some plugins need helper programs, listed in their config. Ruvi installs and updates them with the plugin, by `version` only, and never runs them:

```toml
[plugin.ruvi-harness.config.agents.claude]
kind    = "driver"
url     = "https://github.com/Rue0612/ruvi-harness-claude-driver"
version = "0.1"
sites   = ["api.example.com"]  # what the plugin's service reaches for it
```

### Services

A plugin may bring one program that goes on after Ruvi closes, such as the daemon that runs AI agents. It runs in a sandbox of its own, and only if you give it a section:

```toml
[plugin.my-plugin.service]
allow = ["project-read", "exec", "listen-local"]
```

Ruvi installs its files with the plugin, checked and locked the same way. `ruvi --sync` puts back one that is gone, and removing the plugin deletes them. More in `:help plugin-service`.

## The `:packages` screen

It shows what is installed: a row for each language, with its syntax (colors and folds) and its server, then the plugins. The details of the selected row are beside the list, or under it in a narrow window. A server of several languages has one row, such as `C and C++`.

It also lists what `config.toml` asks for and is missing, what failed, and what you just removed, until you close it. It does not list what you could install. To install a language:

```sh
ruvi --install-grammar lua
ruvi --install-server lua_ls
```

When you open a file whose language isn't installed and Ruvi has it in its catalog, a message says so with the command, once for each language until you quit. `:checkhealth` lists those of the open files. Ruvi installs nothing by itself. Run the command in a terminal, then open Ruvi again. To hear nothing about a language, add it to `treesitter.disabled`.

Or add it to `ensure_installed` under `[treesitter]` or `[servers]`; Ruvi installs it at the next start.

The marks:

- `✓` — Installed, or a server found in `$PATH`
- `↑` — Update available (`1.0.0 → 2.0.0`)
- `·` — Not installed, or no build for this platform
- `✗` — Failed; the details say why
- `?` — Installed, but not in the catalog, or a plugin not in `config.toml`

Keys:

- `j` / `k`, `<Down>` / `<Up>`, `<C-n>` / `<C-p>` — Move (`g` / `G`: first / last). A click selects a row and the wheel moves
- `<Tab>` — Hide or show the details. `packages.details = false` opens the screen without them
- `i` — Install what the row lacks. A server found in `$PATH` gets Ruvi's own copy
- `u` — Update the row; a plugin goes to the newest release its `version` allows
- `U` — Update everything
- `X` — Remove the row, after a question that names each package: `y` removes, `n`, `<CR>` or `<Esc>` keeps them
- `r` — Roll back, or bring back what you just removed. It says which packages of the row have no previous version
- `/` — Filter by name, kind or state (`update`, `failed`); `<CR>` keeps the filter
- `<Esc>` — Clear the filter, then the message, then close
- `:` — Close and open the command line
- `q` — Close; changes go on in the background, and what they say at the end waits for you here

New plugin releases are only checked when you press `u` or `U`. A package in `ensure_installed` comes back at the next start if you remove it. After you close the screen, `ruvi --rollback-grammar`, `--rollback-server` or `--rollback-plugin` brings back a removed package. Theme keys: `packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`, `packages_busy_fg`.

## Commands

- `:packages` — Open the screen
- `ruvi --sync` — Install what `config.toml` and `packages.lock` ask for

The others are in `:help cli`.

## Files

- `~/.config/ruvi/packages.lock` — Locked versions
- `~/.local/share/ruvi/grammars/<lang>/` — Grammars: the compiled parser, its queries and their licenses. The C source is removed after compiling; `ruvi --update-grammar all` also removes it from grammars installed by an earlier Ruvi
- `~/.local/share/ruvi/servers/<name>/` — Servers
- `~/.local/share/ruvi/plugins/<name>/` — Plugins
- `~/.local/share/ruvi/plugin-sidecars/<plugin>/<name>/` — Sidecars
- `~/.local/share/ruvi/plugin-programs/<plugin>/<name>/` — The programs that sidecars run
- `~/.local/share/ruvi/plugin-services/<plugin>/<version>/` — The files of a plugin's service
- `.prev/<name>/` — The previous version, inside each of these folders, except `plugin-services`
