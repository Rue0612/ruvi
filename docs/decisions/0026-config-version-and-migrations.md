# 0026. `config.toml` carries a `config_version`; Ruvi migrates older files

- Status: accepted
- Decided by: Rue, 2026-12-16

## Context
The format of `config.toml` has already changed twice before the first
release (decisions 0020 and 0023). Each change left code behind that reads or
reports the old form, and every later change would add more of it, spread
over the parser and the startup messages. Ruvi needs one place that knows how
the file looked in the past, so the rest of the code reads only the current
format.

## Decision
- `config.toml` has a top-level integer `config_version`, the format of the
  file. The shipped config writes it on its first line. A file without it is
  version 1, the format before this decision (no release had it yet).
- Ruvi knows the current version and one migrator per step (1 to 2, 2 to 3,
  ...). A migrator is a small function from the document of one version to
  the next; they run in order, from the file's version to the current one.
- Migration runs because the version is older, never because loading failed.
- Ruvi rewrites the file after migrating it. It first saves the text it read
  as `config.toml.bak`, next to `config.toml` (replacing an older backup),
  then writes the new text. The rewrite goes through `toml_edit`, so comments,
  blank lines and the order of keys survive. The user sees one message:
  which versions, and where the backup is.
- When the file cannot be rewritten (read-only, a link into a read-only
  store), Ruvi uses the migrated settings in memory and says so on every
  start until the file is updated.
- A `config_version` newer than the running Ruvi, or one that is not a
  whole number from 1 up, is an error: Ruvi does not read the file, uses its
  defaults and says which version it supports. It never writes such a file.
- Ruvi migrates only its own keys. What is inside `[plugin.<name>.config]`
  belongs to that plugin and is passed through untouched; a plugin versions
  its own options if it needs to.
- Migrator 1 to 2 is the change of decision 0023: `[[plugin]]` entries and
  `[plugins.<name>]` tables become `[plugin.<name>]`, and the settings of
  `[plugins]` move to `[plugin_host]`. It replaces the startup warning 0023
  added, so the old forms are no longer reported anywhere else in the code.
  When the old file cannot be migrated unambiguously (an entry with no name,
  a plugin declared in both forms), Ruvi leaves the file as it is and says
  what to fix.

## Rationale
The version number makes the choice exact and cheap. Loading parses the file
once, as before; only a file whose version is not the current one takes the
slower path. A load error is a poor trigger: an old file that happens to
still parse would be read with its old meaning, silently. Keeping each
migrator to one step keeps it small and testable with a sample of the older
file, the same idea as Cargo's `edition`. The cost is keeping old migrators
for a long time, which is cheaper than old-form checks spread over the code.

## Alternatives rejected
- Migrate when loading fails: a file that is still valid but means something
  else under the new format would pass without migrating.
- Migrate only in memory and warn, never rewriting the file: the warning
  would show on every start until the user edits the file by hand, and every
  Ruvi would keep paying for the migration.
- Keep the 0023 warning and start migrators at the next change: leaves one
  more place that knows the old forms, the thing this decision removes.
- Let Ruvi migrate plugin options too: Ruvi does not know their format;
  each plugin owns it.
