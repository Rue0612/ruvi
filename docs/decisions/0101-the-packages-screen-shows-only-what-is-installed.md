# 0101. The packages screen shows only what is installed

Accepted, 2026-12-29.

**Decision:**
- `:packages` lists what is installed or found in `$PATH`, what `config.toml` asks for, what failed, and what was removed while it is open. It does not list what could be installed.
- One row for each language, with its syntax and its server. A server of several languages puts them on one row.
- The details of the selected row are beside the list. `<Tab>` hides them, and `packages.details` sets how the screen opens.
- A change to more than one package of a row is named, package by package, before it runs.

**Why:** managing what is there and finding something new are different jobs. A store will be a plugin of its own. What is installed, from where, and how it is checked stay as they were.

**Limits:** until the store exists, a new language is installed with `ruvi --install-grammar`, `ruvi --install-server` or `ensure_installed`, not from inside the editor.

**Rejected:**
- A second tab with the catalog: the store belongs to a plugin.
- One row for each package: syntax and server of a language read apart.
