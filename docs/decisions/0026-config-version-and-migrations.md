# 0026. `config.toml` has a `config_version`, and Ruvi migrates older files

Accepted, 2026-12-16

**Decision:**
- `config_version` is the file's format. A file without it is version 1.
- One small migrator per step, run in order, only because the version is older.
- Ruvi saves the old text as `config.toml.bak`, then rewrites the file, keeping comments and order, and says so once. If it can't write, it migrates in memory and says so on every start.
- A newer or invalid version is an error: defaults apply and the file is not touched.
- An old file that is ambiguous is left alone, with a message on what to fix.
- Ruvi migrates only its own keys. `[plugin.<name>.config]` belongs to the plugin.
- Step 1 to 2 applies 0023.

**Why:** one place knows the old formats, and the rest of the code reads only the current one.

**Rejected:**
- Migrating when loading fails: an old file that still loads would be read with the wrong meaning.
- Only in memory: a warning on every start.
- Warnings spread over the code: what this removes.
- Migrating plugin options: Ruvi doesn't know their format.
