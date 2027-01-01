# 0038. Ruvi asks before it applies files that can run on their own

Accepted, 2026-12-24

**Decision:** `<leader>hf` asks once per review when a file with an accepted change can run without you calling it. The question names each file and when it runs, and starts on "Keep reviewing".
- **What counts:** what a build runs or is told to run (`build.rs` or the script a manifest names, procedural macros, manifests, `.cargo/`, the toolchain file), rust-analyzer's settings, git hook folders, `.vscode/`, settings and orders of AI agents, and CI jobs.
- **Ruvi looks for itself,** by path and by the project's `Cargo.toml` files, for reviews of any plugin.
- **Scripts don't count:** they wait to be called.

**Why:** your files change only when you finish, so that is the last moment to look again. One question names everything, and a review without such files never asks.

**Rejected:**
- Ask at each accepted file: many questions in one review, answered without reading.
- Only a note in the review bar: nothing stops the accept.
- Let the plugin say which files run: a plugin that doesn't say would skip the question.
- A question for every file with code: it would always appear.

**Amended, 2026-12-31:** any `Cargo.toml` of the project or of the review can name what a build runs, not only the nearest one above the file.
- **Scripts:** every file in `build`, one or a list, also outside the crate's folder.
- **Procedural macros:** `proc-macro = true` or the `proc-macro` crate type, and the source that `[lib]` names, wherever it is.
- **When they are read:** each time before the question. The marks on the map ([0130](0130-ruvi-marks-the-changes-of-a-review.md)) use one reading per review, so that they never slow down typing. Manifests that Git ignores are not read, and a search ends after 500,000 files and folders.
- **ruvi-harness uses the same list** for its own marks.

**Amended, 2027-01-01:** CI jobs of more services than GitHub's count too, by the name of their file or folder: GitLab, CircleCI, Travis, Drone, Cirrus, Woodpecker, Buildkite, Semaphore, TeamCity, AppVeyor, Azure, Bitbucket, Jenkins, SourceHut, Gitea and Forgejo. So does an `action.yml` or `action.yaml` in any folder, which a job can call as an action. ruvi-harness still has only GitHub's in its own marks.
