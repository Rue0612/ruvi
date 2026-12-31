# 0136. A project's server answers in the libraries it names

Accepted, 2026-12-30. Changes [0035](./0035-language-servers-and-worktrees.md) for library files.

**Decision:**
- When `gd` or another jump of a language server opens a file outside its project, Ruvi asks once per project whether that server may answer there too. A yes attaches the file to the server that is already running. Nothing new starts.
- `trusted_roots.toml` keeps the yes and the no. `:trust libraries` asks again. An answer counts only while the project is trusted, and goes away with the trust.
- Only files that this server named since Ruvi started count, and never one in a plugin's folder. Any other file outside the project keeps the question of 0035.
- The edits of a server (rename, code actions, formatting) apply only when every file is in a trusted folder, so never in a library.

**Why:** in a library, Ruvi asked to trust its folder and started a second server for it, which takes long and a lot of memory. The project's server has read the library already, and runs none of its code because the file is open.

**Rejected:**
- Attach without a question: Rue wants to be asked.
- Ask for each library: a Rust project uses dozens of them.
- Trust the folders of Cargo and rustup: any file there would then start a server.
