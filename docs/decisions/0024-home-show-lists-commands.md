# 0024. `home/show` lists the commands the user can type

- Status: proposed (accepted when Rue merges the PR)
- Decided by: Rue, 2026-12-16

## Context
Rue wants the home screen to show command hints like Neovim's intro
(`:help`, `:Packages`, `:q`), and a plugin's command (`:Harness`) only when
that plugin is installed. The home is drawn by a plugin (decision 0019),
which cannot know which plugins are installed or which commands exist.

## Decision
- `home/show` gets params `{ "commands": [{ "name", "desc" }] }`: every
  command the user can type when the home opens. Built-ins come first, each
  alias as its own entry (`quit`, `q`), with the description completion
  shows; then the commands the installed plugins declare in their manifests.
- The home plugin decides which ones to show and how. `ruvi-home` shows the
  ones its config lists (`hints`) that are in `commands`, with their `desc`.
- The field is additive: a plugin that ignores params is unchanged, and a
  home plugin reading `{}` from an older Ruvi sees no commands.

## Rationale
One additive field on a notification Ruvi already sends: no new method, no
round trip, no new capability. Descriptions come from the same place as
completion, so a third-party plugin's hint reads like its completion entry.
The list is computed once, after Frame 1, so startup is unchanged.

## Alternatives rejected
- A new `commands/list` request: one more method and a round trip for data
  that fits in `home/show`.
- Send only the installed plugin names: the home would have to know each
  plugin's commands and descriptions.
- Fixed hints in `ruvi-home` with no list from Ruvi: it cannot hide
  `:Harness` when `ruvi-harness` is not installed.
- Ruvi draws the hints itself under the home: the home's content belongs to
  its plugin (0019), and another home may want other hints or none.
- Read Ruvi's `config.toml` or lock file from the plugin: couples the plugin
  to Ruvi's file formats and paths.

## Known limits
Commands a plugin registers at run time (`command/register`) after the home
opens are not in the list.
