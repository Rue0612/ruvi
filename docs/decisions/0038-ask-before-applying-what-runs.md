# 0038. Ruvi asks before it applies files that can run on their own

Accepted, 2026-12-24

**Decision:** `<leader>hf` asks once per review when a file with an accepted change can run without you calling it. The question names each file and when it runs, and starts on "Keep reviewing".
- **What counts:** what a build runs or is told to run (`build.rs` or the script the manifest names, procedural macros, manifests, `.cargo/`, the toolchain file), rust-analyzer's settings, git hook folders, `.vscode/`, settings and orders of AI agents, and CI jobs.
- **Ruvi looks for itself,** by path and by the crate's `Cargo.toml`, for reviews of any plugin.
- **Scripts don't count:** they wait to be called.

**Why:** your files change only when you finish, so that is the last moment to look again. One question names everything, and a review without such files never asks.

**Rejected:**
- Ask at each accepted file: many questions in one review, answered without reading.
- Only a note in the review bar: nothing stops the accept.
- Let the plugin say which files run: a plugin that doesn't say would skip the question.
- A question for every file with code: it would always appear.
