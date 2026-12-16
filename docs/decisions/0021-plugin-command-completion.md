# 0021. Plugin command arguments complete from the manifest and the plugin

- Status: accepted
- Decided by: Rue, 2026-12-16

## Context
The `:` completion popup only knew built-in commands. Plugin commands
(`:Harness`) were not offered, and nothing completed their arguments
(`new`, `list`, `open`, agent ids like `claude-1`). Completing arguments
needs the plugin API to say which values an argument can take, and some of
them (agent ids) only the running plugin knows.

## Decision
- Plugin commands (manifest and `command/register`) show in the popup after
  the built-ins, with their `desc`. No API change.
- **Static values:** a manifest command (and `command/register`) may list
  `args = [{ name, desc }]`, the values of its first argument. They show at
  once, even before the plugin starts.
- **Dynamic values:** a command with `complete = true` may be asked
  `command/complete { name, args }` (Ruvi → plugin request) and answers
  `{ items: [{ name, desc }] }` with every value the argument being typed
  can take. Ruvi ranks them by what is typed.
- Performance rules for the question: only to a running plugin (completion
  never starts one); one question per argument position while `:` is open,
  asked again when `:` reopens; asked and answered off the editor thread,
  merged into the popup when it arrives, never waited for; 1 s timeout;
  at most 1000 values kept; an error or a late answer is no values.

## Rationale
Static values cover subcommands, the common case, with zero cost and no
running plugin. The question covers values only the plugin knows, without
ever delaying typing. Both are opt-in per command, so existing plugins are
unchanged.

## Alternatives rejected
- Static values only: cannot complete agent ids or other live values.
- Ask the plugin only: nothing completes before the plugin starts, and every
  argument costs a round trip.
- Ask on every key: wasteful; the plugin returns all values and Ruvi filters
  them locally instead.
- Start the plugin to ask: completion must never start a process.
