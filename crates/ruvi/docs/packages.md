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

## Compiled grammars

A grammar is code that runs inside Ruvi. For each one in Ruvi's catalog there can be a compiled version, from https://github.com/Rue0612/ruvi-grammars:

- Ruvi has the SHA-256 of each file inside it. If a download doesn't match, nothing is installed, and Ruvi doesn't compile it instead.
- `packages.lock` keeps the address and the hash with the version.
- With no compiled version for your platform, for the locked commit, or for an entry of your own in `grammars.toml`, Ruvi fetches the source with `git` and compiles it. That needs a C compiler.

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
- `[plugin.<name>.service]` — Lets the plugin's service run, with its own `allow` (`:help plugin-service`)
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

It lists every grammar, server and plugin, with one of these states:

- `installed` — At the wanted version
- `update available` — Another version is wanted (`1.0.0 -> 2.0.0`)
- `not installed` — Press `i`
- `found in PATH` — Already on your machine; `i` installs Ruvi's copy anyway
- `no build for this platform` — Ruvi can't install it here
- `not in catalog` — Installed, but no longer in the catalog
- `not in config` — A plugin not listed in `config.toml`: only remove or roll back
- `failed` — Select it to see the error

Keys:

- `j` / `k`, `<Down>` / `<Up>`, `<C-n>` / `<C-p>` — Move (`g` / `G`: first / last)
- `i` — Install
- `u` — Update; a plugin goes to the newest release its `version` allows
- `U` — Update everything
- `X` — Remove, after a question: `y` removes, `n`, `<CR>` or `<Esc>` keeps it
- `r` — Roll back, or bring back a removed package
- `/` — Filter by name, kind or state (`update`, `failed`); `<CR>` keeps the filter
- `<Esc>` — Clear the filter, then the message, then close
- `q` — Close; changes go on in the background, and what they say at the end waits for you here

New plugin releases are only checked when you press `u` or `U`. A package in `ensure_installed` comes back at the next start if you remove it. Theme keys: `packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`, `packages_busy_fg`.

## Commands

- `:packages` — Open the screen
- `ruvi --sync` — Install what `config.toml` and `packages.lock` ask for

The others are in `:help cli`.

## Files

- `~/.config/ruvi/packages.lock` — Locked versions
- `~/.local/share/ruvi/grammars/<lang>/` — Grammars: the compiled parser, its queries and their licenses. When Ruvi compiles one, the C source is removed after; `ruvi --update-grammar all` also removes it from grammars installed by an earlier Ruvi
- `~/.local/share/ruvi/servers/<name>/` — Servers
- `~/.local/share/ruvi/plugins/<name>/` — Plugins
- `~/.local/share/ruvi/plugin-sidecars/<plugin>/<name>/` — Sidecars
- `~/.local/share/ruvi/plugin-programs/<plugin>/<name>/` — The programs that sidecars run
- `~/.local/share/ruvi/plugin-services/<plugin>/<version>/` — The files of a plugin's service
- `.prev/<name>/` — The previous version, inside each of these folders, except `plugin-services`
