# Packages (grammars, language servers and plugins)

Ruvi manages its own packages, like cargo manages crates: Tree-sitter
grammars (`:help grammars`) and language servers (`:help lsp`).

- **Declarative.** `config.toml` says what to keep installed:
  `[treesitter] ensure_installed` and `[servers] ensure_installed`, plus `[plugin.<name>]` tables for external plugins.
- **Locked.** Every install records its exact version in
  `~/.config/ruvi/packages.lock`: the git commit of a grammar, the release
  of a server with the SHA-256 of each platform's download, or the commit of
  a plugin with the SHA-256 of its prebuilt executable. Keep this file
  with your `config.toml`: on another machine Ruvi installs exactly the same
  versions. The file is generated; do not edit it by hand.
- **Bounded.** A download, `git` ones included, stops after 512 MiB, one hour,
  or a minute without progress. A package stops unpacking at 1 GiB or 100,000
  files (512 MiB for a single `.gz` file).
- **Atomic.** A package is downloaded, checked and built in a staging
  directory, and replaces the installed version only when it is complete.
  If anything fails (network, checksum, compiler), the installed version
  stays as it was and the error says what went wrong.
- **Undoable.** The version an install, update or removal replaced is kept
  in `.prev/` next to the packages. `--rollback-grammar` and
  `--rollback-server` swap it back; running them again redoes the change.
- **Safe to run twice.** Only one Ruvi changes packages at a time; another
  one waits (command line) or skips its background sync.

## Sync

After the first frame is drawn, Ruvi syncs in the background: it installs
what `ensure_installed`, the `[plugin.<name>]` tables and `packages.lock`
list but is missing or at another version than the locked one. Startup never
waits for it. A plugin it installs is loaded right away, without a restart:
its commands and keys work, and when it is the `home` plugin and you have not
started working yet, the home screen shows (decision 0019). A plugin that
cannot be installed (no network, for example) shows one message on the
command line, and Ruvi tries again at the next start. A server listed in
`[servers] ensure_installed` that is already in `$PATH` (system package,
rustup, Mason) is used as is and not installed. A server with no release
and no crate (`jsonls`) is never installed by Ruvi: it shows a warning with
the command for your package manager and uses the server once it is in
`$PATH`. Ruvi does not use npm and does not run `pacman`, `winget` or other
system package managers itself. Packages you installed and
did not list are left alone.

`ruvi --sync` does the same in the terminal and prints every change.

## Updating

The lockfile only changes when you ask. Each Ruvi release pins newer
versions in its catalog; `ruvi --update-grammar all` and
`ruvi --update-server all` move installed packages to them and rewrite
`packages.lock`.

## External plugins

Everything every editor user needs is built into Ruvi. A plugin is only for
an optional, external integration (an AI harness, for example). Plugins work
by **releases**, like crates in cargo. Declare one in `config.toml`:

```toml
[plugin.harness]
url     = "https://github.com/someone/ruvi-harness"
version = "1.2"
```

- The name is the table header (`[plugin.harness]`); do not write `name`
  inside. The plugin's own options go in `[plugin.harness.config.*]`, and
  per-project overrides in `[[plugin.harness.projects]]`, anywhere in the
  file. How Ruvi runs plugins (restarts, timeouts, window sizes) is set in
  `[plugin_host]` (`:help plugin_host.max_restarts`).
- The older forms, `[[plugin]]` with `name = "..."` and `[plugins.<name>]`
  (decision 0023), belong to `config_version` 1. Ruvi migrates such a file
  on start: each plugin becomes `[plugin.<name>]` and the settings of
  `[plugins]` move to `[plugin_host]`, with the old file kept as
  `config.toml.bak` (`:help config_version`).
- `version` is a semver requirement, written like in `Cargo.toml`: `"1.2"`
  means `^1.2` (any `1.x` from `1.2.0`), `"=1.2.3"` is exact, `">=1, <2"`
  works too. It is matched against the repository's release tags (`v1.2.3`
  or `1.2.3`). Pre-releases (`1.3.0-beta.1`) are never picked unless the
  requirement names one. Branches are not supported.
- Ruvi resolves the newest matching release once and records the release and
  its full commit hash in `packages.lock`. After that, `ruvi --sync` and
  startup install exactly the locked commit, so a new release never upgrades
  you by surprise.
- If the release tag was **moved** to another commit since it was locked,
  Ruvi refuses to install it and says so. Only `ruvi --update-plugin <name>`
  moves to the newest release that matches `version`, and rewrites the lock.
- No release tags? Use `rev = "<full 40-character commit hash>"` instead of
  `version` (not both). Short hashes, tags and branches are refused there.
- `url` is `https://...`, `ssh://...`, `git@host:path`, or an absolute path.
  `name` is letters, digits, `_` and `-`.
- Installing **fetches the source** into
  `~/.local/share/ruvi/plugins/<name>/source/`. A plugin that ships
  prebuilt executables (`[release]` in its `ruvi-plugin.toml`) also gets
  the one for your platform from its GitHub release, checked by SHA-256
  like a language server's download; the hash goes into `packages.lock`
  (`binaries`), so another machine gets the exact same file. Ruvi never
  builds a plugin and runs nothing from it on install, and git hooks are
  disabled. A `rev` entry has no release, so it installs the source only
  (for a plugin's developer, who builds it there; `:help plugin-release`).
  Ruvi runs an installed plugin when it is first used (`:help plugin-api`),
  on Linux inside the plugin sandbox (`:help plugin-sandbox`). Without a
  sandbox it needs `allow_unsandboxed` (below).
- `allow = ["ui", ...]` grants the plugin capabilities (default: none). See
  `:help plugin-api` for the list and for writing a plugin.
- `env = ["ANTHROPIC_API_KEY", ...]` passes those environment variables to
  the plugin (default: none). Otherwise a plugin sees only a few basic ones
  like `PATH` and `HOME`, never your API keys (`:help plugin-env`).
- `allow_unsandboxed = true` lets the plugin run where Ruvi has no sandbox for
  it, such as macOS and native Windows (default `false`: the plugin does not
  start there; `:help plugin-sandbox`, "Without a sandbox").
- The previous version is kept for `--rollback-plugin`. A plugin that is
  installed but no longer in `config.toml` is left alone until you run
  `ruvi --remove-plugin <name>`.
- Bad entries (no `version` or `rev`, both, an invalid requirement, a name
  used twice, no matching release) are reported with the entry and are not
  installed; the other packages still are.
- Some plugins also download helper programs that you list in their
  config, such as the agent drivers of `ruvi-harness`:

  ```toml
  [plugin.ruvi-harness.config.agents.claude]
  kind    = "driver"
  url     = "https://github.com/Rue0612/ruvi-harness-claude-driver"
  version = "0.1"
  ```

  Each table with a `url` is a **sidecar**: sync installs the release that
  `version` allows, checks its SHA-256 and pins it in `packages.lock`, right
  after the plugin, and `--update-plugin` moves it with the plugin. Only
  what you list is downloaded. Reports call it `<plugin>/<name>`
  (`ruvi-harness/claude`). A sidecar needs `version` (no `rev`), and is
  never run by Ruvi: the plugin runs it (`:help plugin-sidecars`).

## The `:Packages` screen

`:Packages` opens a float that lists every grammar and language server Ruvi
knows, every `[plugin.<name>]` table of `config.toml`, plus anything installed that
the catalog or `config.toml` no longer lists. Each row shows where the package
stands:

- `installed` — Installed by Ruvi at the version the catalog pins
- `update available` — Installed, but the catalog pins another version
  (`1.0.0 -> 2.0.0`)
- `not installed` — In the catalog; press `i` to install it
- `found in PATH` — A server that is already on your machine, so Ruvi uses it
  and does not install its own (press `i` to install Ruvi's copy anyway)
- `no build for this platform` — Ruvi cannot install this server here
- `not in catalog` — Installed, but the catalog does not list it
- `not in config` — A plugin that is installed but has no `[plugin.<name>]` table
  (it can only be removed or rolled back)
- `failed` — The last install or update failed; the error is shown under the
  list while the row is selected

Keys:

- `j` / `k`, `<Down>` / `<Up>`, `<C-n>` / `<C-p>` — Move (`g` / `G`: first / last)
- `i` — Install the selected package
- `u` — Update the selected package to the catalog's pinned version. A
  plugin moves to the newest release that its `version` allows
- `U` — Update every package with an update available, and check every
  plugin for a newer release
- `X` — Remove the selected package (kept as the previous version)
- `r` — Roll back to the previous version, or bring back a removed package
- `q` / `<Esc>` — Close

Plugins are judged without the network: a plugin is `installed` while it is
from the entry's repository and its release satisfies `version` (or it is at
`rev`), and `update available (1.0.0 (wants 2))` when you changed the entry and
the install has not followed yet. A newer release inside the range is found
when you press `u` or `U`, because that is when Ruvi asks the repository.
Install fetches the source and, for a plugin with releases, its prebuilt
executable; nothing in a plugin is built or run.

Changes run on a background thread through the same package manager as the
command line, so the editor stays responsive and you can close the screen
while they run. Only one change runs at a time; another Ruvi changing
packages shows a "try again" message instead of waiting. A grammar change
reloads highlighting right away. A package listed in `ensure_installed` that
you remove comes back at the next start; the message says so.

Nothing reads the disk or the network until you run `:Packages`. Colors:
`packages_ok_fg`, `packages_outdated_fg`, `packages_failed_fg`,
`packages_busy_fg` (`:help theme`).

## Language servers after a change

Installing, updating, removing or rolling back a server takes effect at once:
the open files attach to the new server (or detach from a removed one) without
reopening them. See `:help config` ("Open files and servers").

## Commands

- `:Packages` — Open the package screen (`:help :Packages`)

- `ruvi --sync` — Install what `config.toml` and `packages.lock` ask for
- `ruvi --install-grammar <LANG>` / `ruvi --install-server <SERVER>` — Install
  (the locked version if `packages.lock` has one)
- `ruvi --update-grammar <LANG|all>` / `ruvi --update-server <SERVER|all>` —
  Move to the catalog's pinned version
- `ruvi --remove-grammar <LANG>` / `ruvi --remove-server <SERVER>` — Remove
  (kept as the previous version)
- `ruvi --rollback-grammar <LANG>` / `ruvi --rollback-server <SERVER>` — Swap
  back to the previous version
- `ruvi --install-plugin <NAME|all>` / `--update-plugin` / `--remove-plugin`
  / `--rollback-plugin` — Same for `[plugin.<name>]` tables
- `ruvi --list-grammars` / `ruvi --list-servers` / `ruvi --list-plugins` —
  Show what is installed

## Files

- `~/.config/ruvi/packages.lock` — Exact installed versions (generated)
- `~/.local/share/ruvi/grammars/<lang>/` — Grammar packages
- `~/.local/share/ruvi/servers/<name>/` — Language servers
- `~/.local/share/ruvi/plugins/<name>/` — Plugin source and `installed.toml`
- `<packages dir>/.prev/<name>/` — The previous version of each package
