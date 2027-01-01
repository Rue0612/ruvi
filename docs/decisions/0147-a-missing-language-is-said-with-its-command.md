# 0147. A missing language is said, with its command

Accepted, 2027-01-01.

**Decision:**
- When the file in use has no colors because its language isn't installed, the message line says so, with the command that installs it. Once for each language until Ruvi quits. It waits for a message that came with the file, and goes away with another file.
- `:checkhealth` has a warning for each such language of the open files.
- Only languages of the catalog, `grammars.toml` included. Nothing is said about one in `ensure_installed`, which Ruvi is already installing, or in `treesitter.disabled`.
- Nothing is downloaded: the user runs the command.

**Why:** the file was plain and nothing explained it.

**Limits:** an open Ruvi doesn't see a language installed in another terminal until it is opened again.

**Rejected:**
- Installing it by itself: opening a file would download and compile code nobody asked for.
- A question with a button: it would take the keyboard each time a new kind of file is opened.
- An option of its own: `treesitter.disabled` already names the languages the user doesn't want.
